use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::{ItemId, Order, SType};
use ttfm::{Item, ItemKind, TagType, TypedTag};

use super::dnd::{self, Origin, Payload, Zone};
use super::identicon::CompactTagChip;
use super::preview::{
    build_close_button, build_mode_switcher, build_nav_pos_label,
    build_preview_body, PreparedImageViewer,
};
use super::{
    ancestor, build_tag_menu, build_type_menu, button, clear, context_menu,
    set_class, tag_menu, Ctx,
};
use crate::app::Msg;
use crate::model::preview::{
    clamp_text_font_size, focus_wheel_step, load_preview, FocusNav,
    FocusPreviewMode, PreviewContent, PreviewKind, TEXT_FONT_SIZE_DEFAULT,
};
use crate::model::tags::{
    display_name, focus_actions_for, focus_type_for_definition,
    format_tag_display, format_tag_label, icon_name, item_path, item_title,
    meta_wildcard_hint, parentdir, parse_tag_title, type_property_badges,
    FocusAction,
};
use crate::model::ui_prefs::{focus_preview_enabled_in, focus_preview_mode_in};

const HANDLE: &str = "item-drag-handle";
const SHIFT_CURSOR_SIZE: i32 = 32;
const SHIFT_CURSOR_HOTSPOT_X: i32 = 2;
const SHIFT_CURSOR_HOTSPOT_Y: i32 = 12;
const COLUMNS: [(&str, &str, i32, fn(&Item) -> String); 4] = [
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

struct Shared {
    ctx: Ctx,
    store: gio::ListStore,
    selection: gtk::MultiSelection,
    trash_mode: Cell<bool>,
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

type FocusRenderState = (
    Vec<Item>,
    Option<bool>,
    Vec<String>,
    bool,
    BTreeMap<String, FocusPreviewMode>,
    BTreeMap<String, bool>,
    Option<FocusNav>,
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardLayout {
    Compact,
    FixedMedium,
    Large,
    Viewer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteBannerIcon {
    Items,
    Tags,
    Types,
}

impl DeleteBannerIcon {
    fn widget_name(self) -> &'static str {
        match self {
            Self::Items => "delete-preview-icon-items",
            Self::Tags => "delete-preview-icon-tags",
            Self::Types => "delete-preview-icon-types",
        }
    }
}

fn build_preview_target_icon() -> gtk::Box {
    let container = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    container.set_widget_name("delete-preview-icon");
    container.add_css_class("delete-preview-icon");

    let items_icon = gtk::Image::from_icon_name("folder-documents-symbolic");
    items_icon.set_widget_name("delete-preview-icon-items");
    items_icon.set_pixel_size(20);
    container.append(&items_icon);

    let tags_icon = super::resource_icon_image(
        "typedtag-symbolic.svg",
        "delete-preview-icon-tags",
        24,
    );
    tags_icon.set_visible(false);
    container.append(&tags_icon);

    let types_icon = super::resource_icon_image(
        "typedtag-type-symbolic.svg",
        "delete-preview-icon-types",
        24,
    );
    types_icon.set_visible(false);
    container.append(&types_icon);
    container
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

#[derive(Clone)]
struct TrashShiftCursor {
    stack: glib::WeakRef<gtk::Stack>,
    grid: glib::WeakRef<gtk::GridView>,
    column: glib::WeakRef<gtk::ColumnView>,
    shared: Weak<Shared>,
    cursor: gdk::Cursor,
    shift_held: Rc<Cell<bool>>,
}

fn column_listview(column: &gtk::ColumnView) -> Option<gtk::Widget> {
    let mut child = column.first_child();
    while let Some(w) = child {
        if w.css_name() == "listview" {
            return Some(w);
        }
        child = w.next_sibling();
    }
    None
}

fn trace_pointer_arrow(cr: &gtk::cairo::Context) {
    cr.move_to(2.0, 12.0);
    cr.line_to(2.0, 26.0);
    cr.line_to(5.5, 22.8);
    cr.line_to(8.2, 28.0);
    cr.line_to(10.3, 26.9);
    cr.line_to(7.6, 21.7);
    cr.line_to(12.2, 21.7);
    cr.close_path();
}

fn paint_shift_deselect_cursor(
    cr: &gtk::cairo::Context,
    size: i32,
) -> Result<(), gtk::cairo::Error> {
    let scale = f64::from(size) / 32.0;
    cr.save()?;
    cr.scale(scale, scale);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    cr.set_line_cap(gtk::cairo::LineCap::Round);

    trace_pointer_arrow(cr);
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cr.set_line_width(2.2);
    cr.stroke_preserve()?;
    cr.set_source_rgba(0.07, 0.07, 0.07, 1.0);
    cr.fill()?;

    // Small dashed square (□) upper-right of the pointer arrow.
    cr.set_line_cap(gtk::cairo::LineCap::Butt);
    cr.set_line_join(gtk::cairo::LineJoin::Miter);
    cr.rectangle(12.5, 7.5, 10.0, 10.0);
    cr.set_dash(&[3.0, 2.0], 1.5);
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cr.set_line_width(2.6);
    cr.stroke_preserve()?;
    cr.set_dash(&[2.4, 2.6], 1.2);
    cr.set_source_rgba(0.07, 0.07, 0.07, 1.0);
    cr.set_line_width(1.3);
    cr.stroke()?;
    cr.set_dash(&[], 0.0);

    // Small minus (-) upper-right of the dashed square.
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.move_to(24.0, 4.0);
    cr.line_to(30.0, 4.0);
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cr.set_line_width(3.2);
    cr.stroke_preserve()?;
    cr.set_source_rgba(0.07, 0.07, 0.07, 1.0);
    cr.set_line_width(1.8);
    cr.stroke()?;
    cr.restore()
}

fn build_shift_deselect_texture() -> Option<gdk::MemoryTexture> {
    let size = SHIFT_CURSOR_SIZE;
    // Cursor construction in widget init cannot propagate errors; on
    // offscreen surface failure we fall back to a named system cursor.
    let mut surface = gtk::cairo::ImageSurface::create(
        gtk::cairo::Format::ARgb32,
        size,
        size,
    )
    .ok()?;
    let cr = gtk::cairo::Context::new(&surface).ok()?;
    paint_shift_deselect_cursor(&cr, size).ok()?;
    drop(cr);
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let bytes = glib::Bytes::from(&*data);
    #[cfg(target_endian = "little")]
    let fmt = gdk::MemoryFormat::B8g8r8a8Premultiplied;
    #[cfg(target_endian = "big")]
    let fmt = gdk::MemoryFormat::A8r8g8b8Premultiplied;
    Some(gdk::MemoryTexture::new(size, size, fmt, &bytes, stride))
}

fn build_shift_deselect_cursor() -> gdk::Cursor {
    if let Some(texture) = build_shift_deselect_texture() {
        return gdk::Cursor::from_texture(
            &texture,
            SHIFT_CURSOR_HOTSPOT_X,
            SHIFT_CURSOR_HOTSPOT_Y,
            None,
        );
    }
    // Fallback when offscreen cursor texture creation fails.
    gdk::Cursor::from_name("crosshair", None)
        .unwrap_or_else(|| gdk::Cursor::from_name("default", None).unwrap())
}

fn shift_after_key(
    key: gdk::Key,
    mods: gdk::ModifierType,
    pressed: bool,
) -> bool {
    if matches!(key, gdk::Key::Shift_L | gdk::Key::Shift_R) {
        return pressed;
    }
    mods.contains(gdk::ModifierType::SHIFT_MASK)
}

impl TrashShiftCursor {
    fn new(
        stack: &gtk::Stack,
        grid: &gtk::GridView,
        column: &gtk::ColumnView,
        shared: &Rc<Shared>,
    ) -> Self {
        Self {
            stack: stack.downgrade(),
            grid: grid.downgrade(),
            column: column.downgrade(),
            shared: Rc::downgrade(shared),
            cursor: build_shift_deselect_cursor(),
            shift_held: Rc::new(Cell::new(false)),
        }
    }

    fn set_shift(&self, shift: bool) {
        if self.shift_held.replace(shift) != shift {
            self.sync();
        }
    }

    fn sync(&self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let active = shared.trash_mode.get() && self.shift_held.get();
        let cur = active.then_some(&self.cursor);
        if let Some(stack) = self.stack.upgrade() {
            stack.set_cursor(cur);
        }
        if let Some(grid) = self.grid.upgrade() {
            grid.set_cursor(cur);
        }
        if let Some(column) = self.column.upgrade() {
            column.set_cursor(cur);
            if let Some(listview) = column_listview(&column) {
                listview.set_cursor(cur);
            }
        }
    }
}

pub struct Items {
    pub root: gtk::Box,
    shared: Rc<Shared>,
    grid: gtk::GridView,
    column: gtk::ColumnView,
    stack: gtk::Stack,
    shift_cursor: TrashShiftCursor,
    preview_bar: gtk::Box,
    preview_icon: gtk::Box,
    preview_confirm: gtk::Button,
    preview_detail: gtk::Label,
    preview_active: Cell<bool>,
    selection_count_override: Cell<Option<usize>>,
    create: gtk::Button,
    missing: Rc<RefCell<Option<TypedTag>>>,
    pill: gtk::Box,
    dimmer: gtk::Overlay,
    card: gtk::Box,
    nav_prev: gtk::Button,
    nav_next: gtk::Button,
    preview_modes: RefCell<BTreeMap<String, FocusPreviewMode>>,
    preview_enabled: RefCell<BTreeMap<String, bool>>,
    text_font_size: Rc<Cell<u16>>,
    focus_nav: Rc<Cell<Option<FocusNav>>>,
    focused: RefCell<FocusRenderState>,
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

fn configure_confirm_label(btn: &gtk::Button) {
    if let Some(label) = btn.child().and_downcast::<gtk::Label>() {
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_xalign(0.0);
    }
}

fn build_preview_bar(
    tx: &super::Tx,
) -> (gtk::Box, gtk::Box, gtk::Button, gtk::Label) {
    let bar = gtk::Box::new(gtk::Orientation::Vertical, 6);
    bar.set_widget_name("delete-preview-bar");
    bar.add_css_class("delete-preview-bar");
    bar.set_margin_start(6);
    bar.set_margin_end(8);
    bar.set_visible(false);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    header.set_widget_name("delete-preview-header");
    let icon = build_preview_target_icon();
    icon.set_valign(gtk::Align::Center);
    let confirm = button("", tx, Msg::ConfirmDeletePreview);
    confirm.set_widget_name("delete-preview-confirm");
    confirm.add_css_class("destructive-action");
    confirm.set_hexpand(true);
    confirm.set_halign(gtk::Align::Start);
    configure_confirm_label(&confirm);
    let cancel = button("キャンセル", tx, Msg::CancelDeletePreview);
    cancel.set_widget_name("delete-preview-cancel");
    cancel.set_valign(gtk::Align::Center);
    header.append(&icon);
    header.append(&confirm);
    header.append(&cancel);

    let detail = gtk::Label::new(None);
    detail.set_widget_name("delete-preview-detail");
    detail.set_hexpand(true);
    detail.set_halign(gtk::Align::Fill);
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    detail.set_ellipsize(gtk::pango::EllipsizeMode::None);

    bar.append(&header);
    bar.append(&detail);
    (bar, icon, confirm, detail)
}

fn is_on_focus_backdrop(gesture: &gtk::GestureClick, x: f64, y: f64) -> bool {
    let picked = gesture
        .widget()
        .and_then(|dimmer| dimmer.pick(x, y, gtk::PickFlags::DEFAULT));
    let on_fg = |w: &gtk::Widget| {
        w.has_css_class("focus-card") || w.has_css_class("focus-nav-side")
    };
    picked.is_some_and(|picked| ancestor(&picked, on_fg).is_none())
}

fn side_nav_button(
    label: &str,
    name: &str,
    tip: &str,
    msg: Msg,
    align: gtk::Align,
    tx: &super::Tx,
) -> gtk::Button {
    let btn = button(label, tx, msg);
    btn.set_widget_name(name);
    btn.add_css_class("focus-nav-side");
    btn.set_tooltip_text(Some(tip));
    btn.set_halign(align);
    btn.set_valign(gtk::Align::Fill);
    btn.set_margin_top(64);
    btn.set_margin_bottom(64);
    btn.set_margin_start(0);
    btn.set_margin_end(0);
    btn.set_visible(false);
    btn
}

fn focus_layer(
    overlay: &gtk::Overlay,
    tx: &super::Tx,
    focus_nav: &Rc<Cell<Option<FocusNav>>>,
) -> (gtk::Overlay, gtk::Box, gtk::Button, gtk::Button) {
    let dimmer = gtk::Overlay::new();
    dimmer.add_css_class("focus-dimmer");
    dimmer.set_visible(false);
    let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    host.set_hexpand(true);
    host.set_vexpand(true);
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("focus-card");
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);
    card.set_vexpand(true);
    card.set_size_request(400, -1);
    let card_scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    card_scroll.connect_scroll(|_, _, _| glib::Propagation::Stop);
    card.add_controller(card_scroll);
    host.append(&card);
    dimmer.set_child(Some(&host));

    let nav_prev = side_nav_button(
        "◀",
        "focus-nav-prev",
        "前のアイテム (←)",
        Msg::StepFocus(-1),
        gtk::Align::Start,
        tx,
    );
    let nav_next = side_nav_button(
        "▶",
        "focus-nav-next",
        "次のアイテム (→)",
        Msg::StepFocus(1),
        gtk::Align::End,
        tx,
    );
    dimmer.add_overlay(&nav_prev);
    dimmer.add_overlay(&nav_next);

    let dimmer_scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    let (nav_scroll, tx_scroll) = (focus_nav.clone(), tx.clone());
    dimmer_scroll.connect_scroll(move |_, _, dy| {
        if nav_scroll.get().is_some() {
            if let Some(delta) = focus_wheel_step(dy) {
                tx_scroll.emit(Msg::StepFocus(delta));
            }
        }
        glib::Propagation::Stop
    });
    dimmer.add_controller(dimmer_scroll);

    dnd::drop_target(&dimmer, tx, || Zone::Center);
    let pressed_backdrop = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    let pressed_on_press = pressed_backdrop.clone();
    click.connect_pressed(move |gesture, _, x, y| {
        let on_backdrop = is_on_focus_backdrop(gesture, x, y);
        pressed_on_press.set(on_backdrop);
        if on_backdrop {
            // Defer closing until release so `dimmer` is never hidden mid-press
            // while pointer/D&D capture or active state tracking is in flight.
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    let tx = tx.clone();
    click.connect_released(move |gesture, _, x, y| {
        if pressed_backdrop.take() && is_on_focus_backdrop(gesture, x, y) {
            tx.emit(Msg::ClickBackground);
        }
    });
    dimmer.add_controller(click);
    overlay.add_overlay(&dimmer);
    (dimmer, card, nav_prev, nav_next)
}

fn member_focus_msg(item: &Item) -> Option<Msg> {
    if item.item_kind == ItemKind::Tag {
        return parse_tag_title(&item_title(item)).map(Msg::FocusTag);
    }
    if item.item_kind == ItemKind::Type {
        return Some(Msg::FocusType(TagType::from(item_title(item))));
    }
    item.id.is_stored().then(|| Msg::FocusItems(vec![item.id]))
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
        let shared_sel = shared.clone();
        selection.connect_selection_changed(move |sel, _, _| {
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
            preview_active: Cell::new(false),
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
        self.preview_active.set(banner.is_some());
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

    pub fn set_focus_preview_modes(
        &self,
        modes: &BTreeMap<String, FocusPreviewMode>,
    ) {
        *self.preview_modes.borrow_mut() = modes.clone();
    }

    pub fn set_focus_preview_enabled(&self, enabled: &BTreeMap<String, bool>) {
        *self.preview_enabled.borrow_mut() = enabled.clone();
    }

    pub fn set_focus_nav(&self, nav: Option<FocusNav>) {
        self.focus_nav.set(nav);
    }

    pub fn set_focus_text_font_size(&self, size: u16) {
        self.text_font_size.set(clamp_text_font_size(size));
    }

    fn mode_for(&self, kind: PreviewKind) -> FocusPreviewMode {
        focus_preview_mode_in(&self.preview_modes.borrow(), kind)
    }

    fn is_enabled_for(&self, kind: PreviewKind) -> bool {
        focus_preview_enabled_in(&self.preview_enabled.borrow(), kind)
    }

    fn sync_side_nav(&self, has_focus: bool, nav: Option<FocusNav>) {
        for btn in [&self.nav_prev, &self.nav_next] {
            btn.remove_css_class("focus-hud-hidden");
            btn.set_can_target(true);
        }
        let Some(nav) = nav.filter(|_| has_focus) else {
            self.nav_prev.set_visible(false);
            self.nav_next.set_visible(false);
            return;
        };
        self.nav_prev.set_visible(true);
        self.nav_next.set_visible(true);
        self.nav_prev.set_sensitive(nav.has_prev());
        self.nav_next.set_sensitive(nav.has_next());
    }

    fn apply_card_layout(&self, layout: CardLayout) {
        set_class(
            &self.card,
            "focus-card-medium",
            layout == CardLayout::FixedMedium,
        );
        set_class(
            &self.card,
            "focus-card-large",
            matches!(layout, CardLayout::Large | CardLayout::Viewer),
        );
        set_class(
            &self.card,
            "focus-card-viewer",
            layout == CardLayout::Viewer,
        );
        match layout {
            CardLayout::Compact => {
                self.card.set_halign(gtk::Align::Center);
                self.card.set_valign(gtk::Align::Center);
                self.card.set_hexpand(false);
                self.card.set_vexpand(true);
                self.card.set_size_request(400, -1);
            }
            CardLayout::FixedMedium => {
                self.card.set_halign(gtk::Align::Center);
                self.card.set_valign(gtk::Align::Center);
                self.card.set_hexpand(false);
                self.card.set_vexpand(true);
                self.card.set_size_request(560, 440);
            }
            CardLayout::Large | CardLayout::Viewer => {
                self.card.set_halign(gtk::Align::Fill);
                self.card.set_valign(gtk::Align::Fill);
                self.card.set_hexpand(true);
                self.card.set_vexpand(true);
                self.card.set_size_request(-1, -1);
            }
        }
    }

    fn build_actions_row(
        &self,
        focused: &[Item],
        stage_pin: Option<bool>,
        preview: bool,
    ) -> gtk::Box {
        let tx = &self.shared.ctx.tx;
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        actions.set_halign(gtk::Align::Center);
        for action in focus_actions_for(focused) {
            if preview && !matches!(action, FocusAction::OpenExternal) {
                continue;
            }
            let btn = match action {
                FocusAction::QueryReplace(q) => {
                    let b = button("↑ 検索", tx, Msg::SetQuery(q));
                    b.add_css_class("suggested-action");
                    b.set_tooltip_text(Some("この条件でクエリを上書き"));
                    b
                }
                FocusAction::QueryAppend(q) => {
                    let b =
                        button("& 追加", tx, Msg::AppendQuery("&".into(), q));
                    b.set_tooltip_text(Some("この条件を & でクエリへ追加"));
                    b
                }
                FocusAction::ShowAsItem(q) => {
                    let b = button("アイテムとして表示", tx, Msg::SetQuery(q));
                    b.set_tooltip_text(Some("定義アイテム自身を一覧へ表示"));
                    b
                }
                FocusAction::OpenExternal => {
                    let b = button("開く (Enter)", tx, Msg::OpenFocused);
                    b.add_css_class("suggested-action");
                    b
                }
                FocusAction::Delete => {
                    let b = button("削除", tx, Msg::DeleteFocused);
                    b.add_css_class("destructive-action");
                    b
                }
            };
            actions.append(&btn);
        }
        if let Some(pinned) = stage_pin.filter(|_| !preview) {
            let (label, tip) = if pinned {
                ("仮置き解除", "一時配置へ戻す")
            } else {
                ("仮置きへ固定", "下ペインの仮置きへ固定")
            };
            let pin = button(label, tx, Msg::ToggleFocusedStagePin);
            pin.set_widget_name("focus-stage-pin");
            pin.set_tooltip_text(Some(tip));
            actions.append(&pin);
        }
        actions.append(&button("閉じる (Esc)", tx, Msg::ClickBackground));
        actions
    }

    fn make_viewer_top_bar(
        &self,
        focused: &[Item],
        title: String,
        toolbar: Option<&gtk::Box>,
        nav: Option<FocusNav>,
        kind: PreviewKind,
        mode: FocusPreviewMode,
    ) -> gtk::Box {
        let tx = &self.shared.ctx.tx;
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_widget_name("focus-viewer-bar");
        top.add_css_class("focus-viewer-bar");
        let label = gtk::Label::new(Some(&title));
        label.add_css_class("title-4");
        label.set_hexpand(true);
        label.set_halign(gtk::Align::Start);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        let paths: Vec<_> = focused.iter().filter_map(item_path).collect();
        dnd::drag_source(&label, move |_| {
            (!paths.is_empty()).then(|| (title.clone(), dnd::files(&paths)))
        });
        top.append(&label);
        if let Some(toolbar) = toolbar {
            top.append(toolbar);
        }
        if let Some(nav) = nav {
            top.append(&build_nav_pos_label(nav));
        }
        top.append(&build_mode_switcher(kind, mode, tx));
        top.append(&build_close_button(tx));
        top
    }

    fn fill_image_viewer(
        &self,
        focused: &[Item],
        title: String,
        nav: Option<FocusNav>,
        viewer: PreparedImageViewer,
        stage_pin: Option<bool>,
        preview: bool,
    ) {
        self.apply_card_layout(CardLayout::Viewer);
        let toolbar = viewer.toolbar().clone();
        let top = self.make_viewer_top_bar(
            focused,
            title,
            Some(&toolbar),
            nav,
            PreviewKind::Image,
            FocusPreviewMode::Large,
        );
        top.add_css_class("focus-hud-bar");

        let actions_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        actions_bar.set_widget_name("focus-hud-actions");
        actions_bar.add_css_class("focus-hud-bar");
        actions_bar
            .append(&self.build_actions_row(focused, stage_pin, preview));

        let nav_tx = nav.is_some().then(|| self.shared.ctx.tx.clone());
        let overlay = viewer.build_overlay(
            &top,
            &actions_bar,
            &[&self.nav_prev, &self.nav_next],
            nav_tx,
        );
        self.card.append(&overlay);
    }

    fn fill_preview_focus(
        &self,
        focused: &[Item],
        title: String,
        kind: PreviewKind,
        mode: FocusPreviewMode,
        nav: Option<FocusNav>,
        built: super::preview::BuiltPreview,
        stage_pin: Option<bool>,
        preview: bool,
    ) {
        let layout = if mode == FocusPreviewMode::Large {
            CardLayout::Large
        } else {
            CardLayout::FixedMedium
        };
        self.apply_card_layout(layout);
        let top = self.make_viewer_top_bar(
            focused,
            title,
            built.toolbar.as_ref(),
            nav,
            kind,
            mode,
        );
        self.card.append(&top);
        self.card.append(&built.body);
        self.card
            .append(&self.build_actions_row(focused, stage_pin, preview));
    }

    fn fill_icon_focus(
        &self,
        focused: &[Item],
        first: &Item,
        title: String,
        prop_badges: &[String],
        nav: Option<FocusNav>,
        stage_pin: Option<bool>,
        preview: bool,
    ) {
        let tx = &self.shared.ctx.tx;
        self.apply_card_layout(CardLayout::Compact);

        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_halign(gtk::Align::End);
        if let Some(nav) = nav {
            top.append(&build_nav_pos_label(nav));
        }
        top.append(&build_close_button(tx));
        self.card.append(&top);

        let is_stack = focused.len() > 1;
        let header = gtk::Box::new(gtk::Orientation::Vertical, 6);
        if is_stack {
            let icon = super::stack_icon_widget(48);
            icon.set_halign(gtk::Align::Center);
            icon.set_widget_name("focus-stack-icon");
            header.append(&icon);
        } else {
            let icon = gtk::Image::from_icon_name(icon_name(first));
            icon.set_pixel_size(48);
            icon.set_widget_name("focus-fallback-icon");
            header.append(&icon);
        }
        let label = gtk::Label::new(Some(&title));
        label.add_css_class("title-2");
        header.append(&label);
        let paths: Vec<_> = focused.iter().filter_map(item_path).collect();
        dnd::drag_source(&header, move |_| {
            (!paths.is_empty()).then(|| (title.clone(), dnd::files(&paths)))
        });
        self.card.append(&header);
        if !prop_badges.is_empty() {
            let props = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            props.set_widget_name("focus-type-props");
            props.add_css_class("focus-props");
            props.set_halign(gtk::Align::Center);
            for badge_text in prop_badges {
                let badge = gtk::Label::new(Some(badge_text));
                badge.add_css_class("focus-prop-badge");
                props.append(&badge);
            }
            self.card.append(&props);
        }
        if focused.len() == 1 {
            if let Some(hint) = meta_wildcard_hint(first) {
                let lbl = gtk::Label::new(Some(hint));
                lbl.set_widget_name("focus-meta-hint");
                lbl.add_css_class("dim-label");
                lbl.set_halign(gtk::Align::Center);
                self.card.append(&lbl);
            }
        }
        if is_stack {
            let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
            for item in focused {
                if let Some(msg) = member_focus_msg(item) {
                    let member = button(&display_name(item), tx, msg);
                    member.add_css_class("flat");
                    member.set_halign(gtk::Align::Start);
                    list.append(&member);
                }
            }
            let scroller = super::scrolled(&list, false);
            scroller.set_max_content_height(280);
            scroller.set_propagate_natural_height(true);
            self.card.append(&scroller);
        }
        self.card
            .append(&self.build_actions_row(focused, stage_pin, preview));
    }

    fn show_focus(&self, focused: &[Item], stage_pin: Option<bool>) {
        let preview = self.preview_active.get();
        let prop_badges = match focused {
            [only] => focus_type_for_definition(only)
                .map(|tag_type| {
                    type_property_badges(
                        &self.shared.ctx.db.type_properties(&tag_type),
                    )
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let modes_map = self.preview_modes.borrow().clone();
        let enabled_map = self.preview_enabled.borrow().clone();
        let nav = self.focus_nav.get();
        let state = (
            focused.to_vec(),
            stage_pin,
            prop_badges.clone(),
            preview,
            modes_map,
            enabled_map,
            nav,
        );
        if *self.focused.borrow() == state {
            return;
        }
        self.focused.replace(state);
        let has_focus = !focused.is_empty();
        set_class(&self.stack, "dimmed-bg", has_focus);
        self.stack.set_can_target(!has_focus);
        self.dimmer.set_visible(has_focus);
        clear(&self.card);
        let Some(first) = focused.first() else {
            self.sync_side_nav(false, None);
            return;
        };
        self.sync_side_nav(true, nav);
        let title = match focused {
            [one] => display_name(one),
            many if many.iter().all(|i| i.item_kind == ItemKind::Tag) => {
                format!("タグスタック ({} 件)", many.len())
            }
            many if many.iter().all(|i| i.item_kind == ItemKind::Type) => {
                format!("Type スタック ({} 件)", many.len())
            }
            many => format!("アイテムスタック ({} 件)", many.len()),
        };
        let content = if focused.len() == 1 {
            load_preview(first)
        } else {
            PreviewContent::None
        };
        let kind = content.kind().filter(|k| self.is_enabled_for(*k));
        let mode = kind.map(|k| self.mode_for(k)).unwrap_or_default();
        if let (
            Some(_),
            PreviewContent::Image { path },
            FocusPreviewMode::Large,
        ) = (kind, &content, mode)
        {
            if let Some(viewer) = PreparedImageViewer::prepare(path) {
                return self.fill_image_viewer(
                    focused, title, nav, viewer, stage_pin, preview,
                );
            }
        }
        let image_drag =
            (focused.len() == 1).then(|| (first.id, title.clone()));
        let built = kind.and_then(|_| {
            build_preview_body(
                &content,
                mode,
                image_drag,
                &self.text_font_size,
                &self.shared.ctx.tx,
            )
        });
        match (kind, built) {
            (Some(kind), Some(built)) => {
                self.fill_preview_focus(
                    focused, title, kind, mode, nav, built, stage_pin, preview,
                );
            }
            _ => {
                self.fill_icon_focus(
                    focused,
                    first,
                    title,
                    &prop_badges,
                    nav,
                    stage_pin,
                    preview,
                );
            }
        }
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

#[cfg(test)]
mod tests {
    use relm4::gtk::gio;
    use relm4::gtk::glib;
    use ttfm::types::ItemId;
    use ttfm::{Item, ItemKind};

    use super::{same_prefix_in_store, should_page_near_end};

    fn sample_item(id: i64) -> Item {
        Item::new_empty(ItemId::Stored(id), ItemKind::File)
    }

    #[test]
    fn near_end_pages_only_when_enabled_and_within_one_page() {
        assert!(!should_page_near_end(false, 900.0, 100.0, 1000.0));
        assert!(!should_page_near_end(true, 500.0, 0.0, 1000.0));
        assert!(!should_page_near_end(true, 799.0, 100.0, 1000.0));
        assert!(should_page_near_end(true, 800.0, 100.0, 1000.0));
        assert!(should_page_near_end(true, 900.0, 100.0, 1000.0));
    }

    #[test]
    fn same_prefix_in_store_counts_matching_leading_items() {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let items = [sample_item(1), sample_item(2), sample_item(3)];
        for item in &items[..2] {
            store.append(&glib::BoxedAnyObject::new(item.clone()));
        }
        assert_eq!(same_prefix_in_store(&store, &items), 2);

        let replaced = [sample_item(1), sample_item(9), sample_item(3)];
        assert_eq!(same_prefix_in_store(&store, &replaced), 1);
    }

    #[test]
    fn show_focus_disables_stack_target_and_dimmer_accepts_drops() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::Items;
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);

            assert!(items.stack.can_target());
            let controllers = items.dimmer.observe_controllers();
            let has_drop_target = (0..controllers.n_items())
                .filter_map(|i| controllers.item(i))
                .any(|obj| obj.is::<gtk::DropTarget>());
            assert!(has_drop_target);

            let item = sample_item(1);
            items.show(false, false, &[item], Some(false), None);
            assert!(!items.stack.can_target());
            assert!(items.dimmer.is_visible());

            items.show(false, false, &[], None, None);
            assert!(items.stack.can_target());
            assert!(!items.dimmer.is_visible());
        });
    }

    #[test]
    fn show_focus_renders_properties_only_for_single_tag_or_type() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;
            use ttfm::TagType;

            use super::Items;
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::model::tags::{
                parse_tag, virtual_tag_item, virtual_type_item,
            };
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);

            let find_props = || -> Vec<String> {
                let mut cur = items.card.first_child();
                while let Some(child) = cur {
                    if child.widget_name() == "focus-type-props" {
                        let mut out = Vec::new();
                        let mut inner = child.first_child();
                        while let Some(badge) = inner {
                            if let Some(lbl) =
                                badge.downcast_ref::<gtk::Label>()
                            {
                                out.push(lbl.label().to_string());
                            }
                            inner = badge.next_sibling();
                        }
                        return out;
                    }
                    cur = child.next_sibling();
                }
                Vec::new()
            };

            let tag = virtual_tag_item(&parse_tag("status:todo").unwrap());
            items.show(false, false, &[tag], None, None);
            assert_eq!(
                find_props(),
                vec!["戦略: Append", "区分: ユーザー定義", "型: string"]
            );

            let builtin = virtual_type_item(&TagType::from("size"));
            items.show(false, false, &[builtin], None, None);
            assert_eq!(
                find_props(),
                vec!["戦略: 編集不可", "区分: 組み込み", "型: integer"]
            );

            items.show(false, false, &[sample_item(1)], None, None);
            assert!(find_props().is_empty());

            let stack = vec![
                virtual_type_item(&TagType::from("size")),
                virtual_type_item(&TagType::from("name")),
            ];
            items.show(false, false, &stack, None, None);
            assert!(find_props().is_empty());

            let tag_all =
                ttfm::TypedTag::new(ttfm::types::SType::TypedTag, "*");
            items.show(false, false, &[virtual_tag_item(&tag_all)], None, None);
            assert!(find_props().is_empty());
            let mut has_hint = false;
            let mut cur = items.card.first_child();
            while let Some(child) = cur {
                if child.widget_name() == "focus-meta-hint" {
                    has_hint = true;
                }
                cur = child.next_sibling();
            }
            assert!(has_hint);
        });
    }

    #[test]
    fn show_delete_preview_toggles_bar_and_focus_readonly_actions() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::{DeleteBannerIcon, Items};
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    sink.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(640, 480, &overlay);

            let bar = items.preview_bar.clone();
            assert!(!bar.is_visible());
            assert!(bar.margin_start() >= 6);
            assert!(bar.margin_end() >= 8);

            items.show_delete_preview(Some((
                DeleteBannerIcon::Tags,
                "以下のアイテムから work:a を取り除く",
                "対象アイテム: 2 件 / 定義削除: 1 件",
                true,
            )));
            items.show(false, false, &[sample_item(1)], Some(false), None);
            assert!(bar.is_visible());

            let header = bar
                .first_child()
                .and_downcast::<gtk::Box>()
                .expect("preview header row");
            assert_eq!(header.widget_name(), "delete-preview-header");
            let icon = header
                .first_child()
                .and_downcast::<gtk::Box>()
                .expect("target icon box");
            let confirm = icon
                .next_sibling()
                .and_downcast::<gtk::Button>()
                .expect("confirm button");
            let cancel = confirm
                .next_sibling()
                .and_downcast::<gtk::Button>()
                .expect("cancel button");
            let detail = header
                .next_sibling()
                .and_downcast::<gtk::Label>()
                .expect("detail label");
            assert!(detail.wraps());
            assert_eq!(detail.ellipsize(), gtk::pango::EllipsizeMode::None);
            let confirm_lbl = confirm
                .child()
                .and_downcast::<gtk::Label>()
                .expect("confirm inner label");
            assert!(confirm_lbl.wraps());
            assert_eq!(
                visible_preview_icon_name(&icon).as_deref(),
                Some("delete-preview-icon-tags")
            );
            assert!(confirm.has_css_class("destructive-action"));
            assert!(confirm.is_sensitive());
            assert_eq!(detail.text(), "対象アイテム: 2 件 / 定義削除: 1 件");

            items.show_delete_preview(Some((
                DeleteBannerIcon::Items,
                "更新後ラベル",
                "更新後詳細",
                false,
            )));
            assert_eq!(
                visible_preview_icon_name(&icon).as_deref(),
                Some("delete-preview-icon-items")
            );
            assert!(!confirm.is_sensitive());
            assert_eq!(
                confirm.parent().as_ref(),
                Some(header.upcast_ref::<gtk::Widget>())
            );
            assert_eq!(
                cancel.parent().as_ref(),
                Some(header.upcast_ref::<gtk::Widget>())
            );
            assert_eq!(confirm.label().as_deref(), Some("更新後ラベル"));
            assert_eq!(detail.text(), "更新後詳細");

            let card_buttons = || -> Vec<String> {
                let mut names = Vec::new();
                let mut stack =
                    vec![items.card.clone().upcast::<gtk::Widget>()];
                while let Some(w) = stack.pop() {
                    if let Some(b) = w.downcast_ref::<gtk::Button>() {
                        if let Some(l) = b.label() {
                            names.push(l.to_string());
                        }
                    }
                    let mut child = w.first_child();
                    while let Some(c) = child {
                        stack.push(c.clone());
                        child = c.next_sibling();
                    }
                }
                names
            };
            let ro_btns = card_buttons();
            assert!(ro_btns.iter().any(|l| l == "開く (Enter)"));
            assert!(ro_btns.iter().any(|l| l == "閉じる (Esc)"));
            assert!(!ro_btns.iter().any(|l| l == "削除"));
            assert!(!ro_btns.iter().any(|l| l == "仮置きへ固定"));

            confirm.emit_clicked();
            cancel.emit_clicked();
            let ctx_main = glib::MainContext::default();
            while ctx_main.iteration(false) {}
            let emitted = seen.borrow().clone();
            assert!(emitted
                .iter()
                .any(|m| matches!(m, Msg::ConfirmDeletePreview)));
            assert!(emitted
                .iter()
                .any(|m| matches!(m, Msg::CancelDeletePreview)));

            items.show_delete_preview(None);
            items.show(false, false, &[sample_item(1)], Some(false), None);
            assert!(!bar.is_visible());
            let rw_btns = card_buttons();
            assert!(rw_btns.iter().any(|l| l == "削除"));
            assert!(rw_btns.iter().any(|l| l == "仮置きへ固定"));
        });
    }

    #[test]
    fn show_focus_applies_preview_modes_nav_and_fallback_classes() {
        crate::on_gtk_thread(|| {
            use std::collections::BTreeMap;
            use std::fs;

            use relm4::gtk;
            use relm4::gtk::prelude::*;
            use ttfm::types::SType;
            use ttfm::{Origin, TypedTag};

            use super::Items;
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::model::preview::{
                FocusNav, FocusPreviewMode, PreviewKind,
            };
            use crate::test_support::TempHome;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            let dir = TempHome::new("items-focus-preview");
            fs::write(dir.join("note.txt"), "alpha\nbeta").unwrap();

            let mut item = sample_item(50);
            item.tags.push(
                TypedTag::new(
                    SType::Parentdir,
                    dir.to_string_lossy().to_string(),
                ),
                Origin::Builtin,
            );
            item.tags
                .push(TypedTag::new(SType::Name, "note.txt"), Origin::Builtin);

            items.set_focus_nav(Some(FocusNav {
                index: 0,
                total: 2,
                has_more: true,
            }));
            items.show(false, false, std::slice::from_ref(&item), None, None);
            assert!(items.card.has_css_class("focus-card-medium"));
            assert_eq!(items.card.size_request(), (560, 440));
            assert!(!items.card.has_css_class("focus-card-large"));
            assert!(items.nav_prev.is_visible());
            assert!(items.nav_next.is_visible());
            assert_eq!(items.nav_prev.valign(), gtk::Align::Fill);
            assert_eq!(items.nav_next.valign(), gtk::Align::Fill);
            assert_eq!(items.nav_prev.margin_top(), 64);
            assert_eq!(items.nav_prev.margin_bottom(), 64);
            assert_eq!(items.nav_prev.margin_start(), 0);
            assert_eq!(items.nav_next.margin_end(), 0);
            let has_scroll = |w: &gtk::Widget| {
                let c = w.observe_controllers();
                (0..c.n_items())
                    .filter_map(|i| c.item(i))
                    .any(|x| x.is::<gtk::EventControllerScroll>())
            };
            assert!(has_scroll(items.dimmer.upcast_ref()));
            assert!(has_scroll(items.card.upcast_ref()));
            assert!(!items.nav_prev.is_sensitive());
            assert!(items.nav_next.is_sensitive());

            let mut modes = BTreeMap::new();
            modes.insert(
                PreviewKind::Text.key().to_string(),
                FocusPreviewMode::Large,
            );
            items.set_focus_preview_modes(&modes);
            items.show(false, false, std::slice::from_ref(&item), None, None);
            assert!(items.card.has_css_class("focus-card-large"));

            let mut disabled = BTreeMap::new();
            disabled.insert(PreviewKind::Text.key().to_string(), false);
            items.set_focus_preview_enabled(&disabled);
            items.show(false, false, &[item], None, None);
            assert!(!items.card.has_css_class("focus-card-medium"));
            assert!(!items.card.has_css_class("focus-card-large"));

            items.show(false, false, &[], None, None);
            assert!(!items.nav_prev.is_visible());
            assert!(!items.nav_next.is_visible());
        });
    }

    fn visible_preview_icon_name(
        container: &relm4::gtk::Box,
    ) -> Option<String> {
        use relm4::gtk::prelude::*;

        let mut child = container.first_child();
        while let Some(w) = child {
            if w.is_visible() {
                return Some(w.widget_name().to_string());
            }
            child = w.next_sibling();
        }
        None
    }

    fn collect_checkboxes(
        root: &relm4::gtk::Widget,
    ) -> Vec<relm4::gtk::Widget> {
        use relm4::gtk::prelude::*;

        let mut all = vec![root.clone()];
        let mut idx = 0;
        while idx < all.len() {
            let mut child = all[idx].first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                all.push(c);
            }
            idx += 1;
        }
        all.into_iter()
            .filter(|w| w.widget_name() == "trash-checkbox")
            .collect()
    }

    fn pump_once() {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
    }

    #[test]
    fn trash_checkbox_visible_and_checked_sync_in_grid_and_list() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::Items;
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(640, 480, &overlay);

            let list = [sample_item(1), sample_item(2)];
            items.set_items(&list, false);
            items.show(false, false, &[], None, None);
            pump_once();

            let grid_root: gtk::Widget = items.grid.clone().upcast();
            let cbs = collect_checkboxes(&grid_root);
            assert_eq!(cbs.len(), 2);
            assert!(cbs.iter().all(|c| !c.is_visible()));

            items.toggle_selected(0);
            items.show(false, true, &[], None, None);
            pump_once();
            assert!(items.stack.has_css_class("trash-mode"));
            assert!(!items.pill.is_visible());
            let checked: Vec<bool> = collect_checkboxes(&grid_root)
                .into_iter()
                .map(|c| c.has_css_class("trash-checkbox-checked"))
                .collect();
            assert_eq!(checked, vec![true, false]);

            items.select_all();
            items.show(true, true, &[], None, None);
            pump_once();
            let col_root: gtk::Widget = items.column.clone().upcast();
            let col_cbs = collect_checkboxes(&col_root);
            assert_eq!(col_cbs.len(), 2);
            assert!(col_cbs
                .iter()
                .all(|c| c.is_visible()
                    && c.has_css_class("trash-checkbox-checked")));
        });
    }

    #[test]
    fn delete_preview_bar_switches_target_icon_and_confirm_sensitivity() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::{DeleteBannerIcon, Items};
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);

            items.show_delete_preview(Some((
                DeleteBannerIcon::Items,
                "削除",
                "0 件",
                false,
            )));
            assert_eq!(
                visible_preview_icon_name(&items.preview_icon).as_deref(),
                Some("delete-preview-icon-items")
            );
            assert!(!items.preview_confirm.is_sensitive());

            items.show_delete_preview(Some((
                DeleteBannerIcon::Tags,
                "除去",
                "1 件",
                true,
            )));
            assert_eq!(
                visible_preview_icon_name(&items.preview_icon).as_deref(),
                Some("delete-preview-icon-tags")
            );
            assert!(items.preview_confirm.is_sensitive());

            items.show_delete_preview(Some((
                DeleteBannerIcon::Types,
                "除去",
                "1 件",
                true,
            )));
            assert_eq!(
                visible_preview_icon_name(&items.preview_icon).as_deref(),
                Some("delete-preview-icon-types")
            );
            assert_eq!(
                preview_icon_pixel_sizes(&items.preview_icon),
                vec![
                    ("delete-preview-icon-items".to_string(), 20),
                    ("delete-preview-icon-tags".to_string(), 24),
                    ("delete-preview-icon-types".to_string(), 24),
                ]
            );
        });
    }

    fn preview_icon_pixel_sizes(
        container: &relm4::gtk::Box,
    ) -> Vec<(String, i32)> {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        let mut out = Vec::new();
        let mut child = container.first_child();
        while let Some(w) = child {
            if let Ok(img) = w.clone().downcast::<gtk::Image>() {
                out.push((img.widget_name().to_string(), img.pixel_size()));
            }
            child = w.next_sibling();
        }
        out
    }

    #[test]
    fn typedtag_symbolic_svg_has_baked_rotation() {
        let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resource/icon/typedtag-symbolic.svg");
        let svg = std::fs::read_to_string(&svg_path)
            .expect("typedtag-symbolic.svg must exist");
        assert!(!svg.contains("transform="), "{svg}");
        assert!(svg.contains("<path"), "{svg}");
    }

    #[test]
    fn trash_mode_rubberband_merges_prior_selection() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::Items;
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            items.set_items(&[sample_item(1), sample_item(2)], false);
            items.toggle_selected(0);
            items.show(false, true, &[], None, None);

            *items.shared.rubberband_base.borrow_mut() =
                Some(items.shared.selection.selection().copy());
            items.shared.selection.select_item(1, true);
            assert_eq!(
                items.selected(),
                vec![ItemId::Stored(1), ItemId::Stored(2)]
            );

            items.shared.rubberband_base.borrow_mut().take();
            items.toggle_selected(0);
            assert_eq!(items.selected(), vec![ItemId::Stored(2)]);
        });
    }

    #[test]
    fn trash_mode_rubberband_survives_gesture_click_stopped() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::gdk;
            use relm4::gtk::prelude::*;

            use super::Items;
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            items.set_items(&[sample_item(1), sample_item(2)], false);
            items.toggle_selected(0);
            items.show(false, true, &[], None, None);

            let ctrls = items.stack.observe_controllers();
            let click = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .filter_map(|c| c.downcast::<gtk::GestureClick>().ok())
                .find(|c| {
                    c.button() == gdk::BUTTON_PRIMARY
                        && c.propagation_phase()
                            == gtk::PropagationPhase::Capture
                })
                .expect("stack must have primary capture GestureClick");
            click.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &0.0f64]);
            click.emit_by_name::<()>("stopped", &[]);

            items.shared.selection.select_item(1, true);
            assert_eq!(
                items.selected(),
                vec![ItemId::Stored(1), ItemId::Stored(2)]
            );

            items.toggle_selected(0);
            assert!(items.shared.rubberband_base.borrow().is_none());
            assert_eq!(items.selected(), vec![ItemId::Stored(2)]);

            items.clear_selection();
            assert!(items.selected().is_empty());
        });
    }

    #[test]
    fn pill_uses_selection_count_override_when_set() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::Items;
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            items.set_items(&[sample_item(1)], false);
            items.toggle_selected(0);
            items.set_selection_count_override(Some(120));
            items.show(false, false, &[], None, None);

            let lbl = items
                .pill
                .first_child()
                .and_downcast::<gtk::Label>()
                .expect("pill label");
            assert_eq!(lbl.label(), "選択中: 120 件");

            items.set_selection_count_override(None);
            items.show(false, false, &[], None, None);
            let lbl = items
                .pill
                .first_child()
                .and_downcast::<gtk::Label>()
                .expect("pill label");
            assert_eq!(lbl.label(), "選択中: 1 件");
        });
    }

    #[test]
    fn trash_checkbox_does_not_expand_list_row_horizontally() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::make_trash_checkbox;

            let cb =
                make_trash_checkbox(true, false, gtk::Align::Center, false);
            assert!(!cb.compute_expand(gtk::Orientation::Horizontal));
            assert!(!cb.compute_expand(gtk::Orientation::Vertical));
        });
    }

    #[test]
    fn should_merge_trash_rubberband_requires_trash_and_no_modifiers() {
        use relm4::gtk::gdk::ModifierType;

        use super::should_merge_trash_rubberband;

        assert!(should_merge_trash_rubberband(
            true,
            false,
            ModifierType::empty()
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            false,
            ModifierType::CONTROL_MASK
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            false,
            ModifierType::SHIFT_MASK
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            false,
            ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK
        ));
        assert!(!should_merge_trash_rubberband(
            false,
            false,
            ModifierType::empty()
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            true,
            ModifierType::empty()
        ));
    }

    #[test]
    fn shift_deselect_cursor_paints_pointer_and_box_minus() {
        use relm4::gtk::cairo;

        use super::{paint_shift_deselect_cursor, SHIFT_CURSOR_SIZE};

        let size = SHIFT_CURSOR_SIZE;
        let mut surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, size, size)
                .unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        paint_shift_deselect_cursor(&cr, size).unwrap();
        drop(cr);
        let bytes = surface.data().unwrap().to_vec();
        let alpha_at =
            |x: i32, y: i32| -> u8 { bytes[((y * size + x) * 4 + 3) as usize] };

        let pointer_ink = (12..29)
            .flat_map(|y| (1..13).map(move |x| alpha_at(x, y)))
            .any(|a| a > 0);
        let box_border_ink = (7..18)
            .flat_map(|y| (12..23).map(move |x| alpha_at(x, y)))
            .any(|a| a > 0);
        assert!(pointer_ink);
        assert!(box_border_ink);

        for y in 11..=13 {
            for x in 16..=18 {
                assert_eq!(
                    alpha_at(x, y),
                    0,
                    "box interior must be clear at ({x}, {y})"
                );
            }
        }

        for (cx, cy) in [(12, 7), (22, 7), (12, 17), (22, 17)] {
            assert!(
                alpha_at(cx, cy) > 0,
                "box corner ({cx}, {cy}) must have ink"
            );
        }
        assert!(alpha_at(17, 7) > 0, "top-edge center dash must have ink");
        for x in [14, 15, 19, 20] {
            assert_eq!(
                alpha_at(x, 7),
                0,
                "top edge must have transparent gap at x={x}"
            );
        }

        assert!(alpha_at(27, 4) > 0, "minus bar must be upper-right of box");
        assert_eq!(alpha_at(27, 21), 0, "lower-right area must stay clear");
    }

    #[test]
    fn build_shift_deselect_cursor_has_texture_and_hotspot() {
        crate::on_gtk_thread(|| {
            use super::{
                build_shift_deselect_cursor, SHIFT_CURSOR_HOTSPOT_X,
                SHIFT_CURSOR_HOTSPOT_Y,
            };

            let cursor = build_shift_deselect_cursor();
            assert!(cursor.texture().is_some());
            assert_eq!(cursor.hotspot_x(), SHIFT_CURSOR_HOTSPOT_X);
            assert_eq!(cursor.hotspot_y(), SHIFT_CURSOR_HOTSPOT_Y);
        });
    }

    #[test]
    fn shift_after_key_tracks_shift_press_release_and_mask() {
        use relm4::gtk::gdk::{Key, ModifierType};

        use super::shift_after_key;

        assert!(shift_after_key(Key::Shift_L, ModifierType::empty(), true));
        assert!(shift_after_key(Key::Shift_R, ModifierType::empty(), true));
        assert!(!shift_after_key(
            Key::Shift_R,
            ModifierType::SHIFT_MASK,
            false
        ));
        assert!(shift_after_key(Key::a, ModifierType::SHIFT_MASK, true));
        assert!(!shift_after_key(Key::a, ModifierType::CONTROL_MASK, true));
    }

    #[test]
    fn trash_shift_cursor_tracks_trash_mode_and_shift_state() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::{column_listview, Items};
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            let listview = column_listview(&items.column)
                .expect("columnview must have listview child");
            let targets: [gtk::Widget; 4] = [
                items.stack.clone().upcast(),
                items.grid.clone().upcast(),
                items.column.clone().upcast(),
                listview,
            ];
            let assert_none = || {
                assert!(targets.iter().all(|w| w.cursor().is_none()));
            };
            let assert_active = || {
                assert!(targets.iter().all(|w| {
                    w.cursor().and_then(|c| c.texture()).is_some()
                }));
            };

            assert_none();

            items.show(false, true, &[], None, None);
            assert_none();

            items.shift_cursor.set_shift(true);
            assert_active();

            items.shift_cursor.set_shift(false);
            assert_none();

            items.shift_cursor.set_shift(true);
            assert_active();
            items.show(false, false, &[], None, None);
            assert_none();
        });
    }

    #[test]
    fn item_drag_handles_do_not_set_grab_cursor() {
        crate::on_gtk_thread(|| {
            use relm4::gtk::{self, glib, prelude::*};

            use super::{Items, HANDLE};
            use crate::app::Msg;
            use crate::model::db::Db;
            use crate::ui::overlay::Panel;
            use crate::ui::Ctx;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&ctx);
            items.set_items(&[sample_item(1)], false);
            let _win = crate::test_window(600, 400, &items.root);
            let main = glib::MainContext::default();
            for _ in 0..20 {
                main.iteration(false);
            }

            let find_handles = |root: &gtk::Widget| -> Vec<gtk::Widget> {
                crate::widget_descendants(root)
                    .into_iter()
                    .filter(|w| w.has_css_class(HANDLE))
                    .collect()
            };

            let grid_handles = find_handles(items.grid.upcast_ref());
            assert!(!grid_handles.is_empty());
            assert!(grid_handles.iter().all(|w| w.cursor().is_none()));

            items.show(true, false, &[], None, None);
            for _ in 0..20 {
                main.iteration(false);
            }
            let col_handles = find_handles(items.column.upcast_ref());
            assert!(!col_handles.is_empty());
            assert!(col_handles.iter().all(|w| w.cursor().is_none()));
        });
    }
}
