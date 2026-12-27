mod delete_banner;
mod focus_overlay;
#[cfg(test)]
mod tests;
mod thumb_view;
mod trash_cursor;
mod view_menu;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::{ItemId, Order, SType};
use ttfm::{Item, ItemKind, TagType, TypedTag};

pub use delete_banner::DeleteBannerIcon;
use delete_banner::{build_preview_bar, configure_confirm_label};
use focus_overlay::{focus_layer, FocusRenderState, InlineEditRequest};
use thumb_view::ThumbController;
#[cfg(test)]
use trash_cursor::{
    build_shift_deselect_cursor, column_listview, paint_shift_deselect_cursor,
    SHIFT_CURSOR_HOTSPOT_X, SHIFT_CURSOR_HOTSPOT_Y, SHIFT_CURSOR_SIZE,
};
use trash_cursor::{shift_after_key, TrashShiftCursor};
use view_menu::ViewMenu;

use super::dnd::{self, Origin, Payload, Zone};
use super::icon_picker::{open_icon_picker_for, IconTarget};
use super::identicon::{
    favorite_icon_widget, identicon_texture, item_card_tab_content,
};
use super::overlay::Panel;
use super::preview::ActiveTextEditor;
use super::{
    ancestor, build_tag_menu, build_type_menu, clear, context_menu, set_class,
    tag_menu, Ctx, Tx,
};
use crate::app::Msg;
use crate::model::dnd::{DefDragItem, DropItemTarget};
use crate::model::favorites::{FavoriteIcon, FavoritesStore};
use crate::model::open_apps::OpenAppPref;
use crate::model::preview::{
    FocusNav, FocusPreviewMode, TEXT_FONT_SIZE_DEFAULT,
};
use crate::model::tags::{
    definition_key, format_item_id_copy_text, format_item_id_tooltip,
    format_tag_display, is_dir, item_path, item_title, parse_tag_title,
    tag_text,
};
use crate::model::view_prefs::{
    card_display_tags, clamp_thumb_text_font_size, column_title,
    compute_grid_layout, compute_list_thumb_size, default_list_columns,
    format_column_cell, item_icon_mode_choices, normalize_list_column_width,
    normalize_list_column_widths, normalize_list_columns,
    resolve_default_item_icon, resolve_default_item_symbol,
    resolve_list_column_width, select_icon_tag, step_view_and_size,
    thumb_display_mode_for, thumb_display_mode_in, CardSize, DefaultItemIcon,
    DefaultItemKind, ItemIconMode, ThumbDisplayMode, ThumbItemKind,
    THUMB_TEXT_FONT_SIZE_DEFAULT,
};

const HANDLE: &str = "item-drag-handle";

pub(in crate::ui::items) fn crisp_identicon_sizes(
    requested: i32,
    scale: i32,
) -> (i32, i32) {
    let display_px = (requested / 5).max(1) * 5;
    let tex_px = display_px * scale.max(1);
    (display_px, tex_px)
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
    halign: gtk::Align,
    valign: gtk::Align,
    can_target: bool,
) -> gtk::Box {
    let cb = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    cb.set_widget_name("trash-checkbox");
    cb.add_css_class("trash-checkbox");
    cb.set_size_request(20, 20);
    cb.set_can_target(can_target);
    cb.set_halign(halign);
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

fn apply_card_size_class(card: &gtk::Box, size: CardSize) {
    let target = size.card_css_class();
    if card.has_css_class(target) {
        return;
    }
    for cls in [
        "item-card-icon-small",
        "item-card-icon-medium",
        "item-card-icon-large",
        "item-card-thumb",
    ] {
        card.remove_css_class(cls);
    }
    card.add_css_class(target);
}

fn resolve_card_tag(
    shared: &Shared,
    card: &gtk::Box,
    tag: &TypedTag,
) -> (String, FavoriteIcon) {
    let query = tag_text(tag);
    if let Some(cached) = shared.tag_icon_cache.borrow().get(&query) {
        return cached.clone();
    }
    let tip = format_tag_display(tag);
    let favs = shared.favorites.borrow();
    let has_theme = favs.icons.iter().any(|e| e.icon.is_some());
    let icon = if has_theme {
        let theme = gtk::IconTheme::for_display(&card.display());
        favs.resolve_query_icon(&query, |n| theme.has_icon(n))
    } else {
        favs.resolve_query_icon(&query, |_| false)
    };
    let entry = (tip, icon);
    shared
        .tag_icon_cache
        .borrow_mut()
        .insert(query, entry.clone());
    entry
}

fn rgba_key(c: gdk::RGBA) -> u32 {
    let r = (c.red().clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = (c.green().clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = (c.blue().clamp(0.0, 1.0) * 255.0).round() as u32;
    let a = (c.alpha().clamp(0.0, 1.0) * 255.0).round() as u32;
    (r << 24) | (g << 16) | (b << 8) | a
}

fn tag_icon_widget(
    shared: &Shared,
    icon: &FavoriteIcon,
    size: i32,
    fg: gdk::RGBA,
    scale: i32,
) -> gtk::Widget {
    let FavoriteIcon::Auto(identicon) = icon else {
        return favorite_icon_widget(icon, size);
    };
    let (display_px, tex_px) = crisp_identicon_sizes(size, scale);
    let key = (*identicon, tex_px, rgba_key(fg));
    let texture = shared
        .identicon_textures
        .borrow_mut()
        .entry(key)
        .or_insert_with(|| identicon_texture(*identicon, tex_px, fg))
        .clone();
    let img = gtk::Image::from_paintable(Some(&texture));
    img.add_css_class("identicon");
    img.set_pixel_size(display_px);
    img.upcast()
}

fn card_tag_widget(
    shared: &Shared,
    icon: &FavoriteIcon,
    fg: gdk::RGBA,
    scale: i32,
) -> gtk::Widget {
    tag_icon_widget(shared, icon, 16, fg, scale)
}

fn build_item_icon(
    shared: &Shared,
    host: &gtk::Box,
    item: &Item,
    pixel_size: i32,
) -> gtk::Widget {
    let mode = shared.icon_mode.borrow().clone();
    let fav_icon = if let Some(tag) =
        select_icon_tag(item, &mode, |t| shared.ctx.db.tag_rank(t))
    {
        resolve_card_tag(shared, host, &tag).1
    } else {
        let defaults = shared.default_item_icons.borrow();
        let kind = DefaultItemKind::for_item(item);
        let has_custom_theme =
            matches!(defaults.get(kind.key()), Some(DefaultItemIcon::Theme(_)));
        if has_custom_theme {
            let theme = gtk::IconTheme::for_display(&host.display());
            resolve_default_item_icon(&defaults, kind, |n| theme.has_icon(n))
        } else {
            resolve_default_item_icon(&defaults, kind, |_| false)
        }
    };
    let widget = tag_icon_widget(
        shared,
        &fav_icon,
        pixel_size,
        host.color(),
        host.scale_factor(),
    );
    widget.set_widget_name("item-main-icon");
    widget.add_css_class("item-main-icon");
    widget.set_halign(gtk::Align::Center);
    widget.set_valign(gtk::Align::Center);
    widget
}

fn build_card_tag_icons(
    shared: &Shared,
    card: &gtk::Box,
    item: &Item,
    max: usize,
) {
    if max == 0 {
        return;
    }
    let tags = card_display_tags(item, max);
    let divider = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    divider.set_widget_name("card-tag-divider");
    divider.add_css_class("card-tag-divider");
    divider.set_halign(gtk::Align::Fill);
    divider.set_hexpand(true);
    card.append(&divider);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    row.add_css_class("card-tag-icons");
    row.set_halign(gtk::Align::Center);
    row.set_size_request(-1, 20);
    let fg = card.color();
    let scale = card.scale_factor();
    for tag in &tags {
        let (tip, icon) = resolve_card_tag(shared, card, tag);
        let chip = card_tag_widget(shared, &icon, fg, scale);
        chip.add_css_class("card-tag-icon");
        chip.set_size_request(20, 20);
        chip.set_halign(gtk::Align::Center);
        chip.set_valign(gtk::Align::Center);
        chip.set_tooltip_text(Some(&tip));
        let payload = Payload::Tag(tag.clone(), Origin::Library);
        dnd::chip_source(&chip, payload, &tip);
        wire_tag_chip(&chip, &shared.ctx, tag, Origin::Library);
        row.append(&chip);
    }
    card.append(&row);
}

fn build_card_title(item: &Item) -> gtk::Widget {
    let title = gtk::Label::new(Some(&item_title(item)));
    title.set_widget_name("item-card-title");
    title.set_single_line_mode(true);
    title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    title.set_hexpand(true);
    title.set_halign(gtk::Align::Fill);
    title.set_xalign(0.5);
    title.set_width_chars(1);
    title.set_max_width_chars(1);
    title.upcast()
}

fn mount_thumb_icon_fallback(
    shared: &Shared,
    host: &gtk::Box,
    thumb_box: &gtk::Box,
    item: &Item,
    w: i32,
    h: i32,
) {
    thumb_box.set_size_request(w.max(32), h.max(24));
    thumb_box.set_overflow(gtk::Overflow::Hidden);
    let icon_px = (w.min(h) * 3 / 5).clamp(24, 96);
    let icon = build_item_icon(shared, host, item, icon_px);
    icon.set_hexpand(true);
    icon.set_vexpand(true);
    thumb_box.append(&icon);
}

fn fill_card(shared: &Shared, card: &gtk::Box, item: &Item, pos: u32) {
    let size = shared.grid_size.get();
    let (pane_w, pane_h) = shared.pane_size.get();
    let layout = compute_grid_layout(size, pane_w, pane_h);
    apply_card_size_class(card, size);
    card.set_size_request(layout.card_width, -1);
    if size.is_thumbnail() {
        let thumb_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thumb_box.add_css_class("thumb-frame");
        thumb_box.set_halign(gtk::Align::Center);
        thumb_box.set_valign(gtk::Align::Center);
        let as_icon =
            thumb_display_mode_for(&shared.thumb_display_modes.borrow(), item)
                == ThumbDisplayMode::Icon;
        if as_icon {
            shared.thumbs.unbind_thumb(pos);
            mount_thumb_icon_fallback(
                shared,
                card,
                &thumb_box,
                item,
                layout.thumb_width,
                layout.thumb_height,
            );
        } else if !shared.list_view.get() {
            shared.thumbs.bind_thumb(
                pos,
                item,
                &thumb_box,
                layout.thumb_width,
                layout.thumb_height,
                card.scale_factor(),
            );
            shared.schedule_visible_sync();
        } else {
            let icon = build_item_icon(shared, card, item, 40);
            icon.set_hexpand(true);
            icon.set_vexpand(true);
            thumb_box.set_size_request(layout.thumb_width, layout.thumb_height);
            thumb_box.append(&icon);
        }
        card.append(&thumb_box);
    } else {
        let icon = build_item_icon(shared, card, item, size.icon_pixel_size());
        card.append(&icon);
    }
    if size == CardSize::IconSmall {
        card.set_tooltip_text(Some(&item_title(item)));
    } else {
        card.set_tooltip_text(None);
        card.append(&build_card_title(item));
    }
    build_card_tag_icons(shared, card, item, size.max_card_tags());
}

fn fill_name(
    shared: &Shared,
    row: &gtk::Box,
    item: &Item,
    pos: u32,
    trash_mode: bool,
    checked: bool,
) {
    row.append(&make_trash_checkbox(
        trash_mode,
        checked,
        gtk::Align::Start,
        gtk::Align::Center,
        false,
    ));
    let size = shared.list_size.get().clamp_for_list();
    let px = size.list_icon_pixel_size();
    if size.is_thumbnail() {
        let (pane_w, pane_h) = shared.pane_size.get();
        let (tw, th) = compute_list_thumb_size(size, pane_w, pane_h);
        let thumb_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thumb_box.add_css_class("thumb-frame");
        thumb_box.set_valign(gtk::Align::Center);
        let as_icon =
            thumb_display_mode_for(&shared.thumb_display_modes.borrow(), item)
                == ThumbDisplayMode::Icon;
        if as_icon {
            shared.thumbs.unbind_thumb(pos);
            mount_thumb_icon_fallback(shared, row, &thumb_box, item, tw, th);
        } else if shared.list_view.get() {
            shared.thumbs.bind_thumb(
                pos,
                item,
                &thumb_box,
                tw,
                th,
                row.scale_factor(),
            );
            shared.schedule_visible_sync();
        } else {
            let icon = build_item_icon(shared, row, item, px);
            icon.set_hexpand(true);
            icon.set_vexpand(true);
            thumb_box.set_size_request(tw, th);
            thumb_box.append(&icon);
        }
        row.append(&thumb_box);
    } else {
        let icon = build_item_icon(shared, row, item, px);
        row.append(&icon);
    }
    let label = gtk::Label::new(Some(&item_title(item)));
    label.set_valign(gtk::Align::Center);
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    row.append(&label);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackKind {
    None,
    Card,
    NameRow,
}

pub(in crate::ui::items) struct Shared {
    pub(in crate::ui::items) ctx: Ctx,
    store: gio::ListStore,
    selection: gtk::MultiSelection,
    pub(in crate::ui::items) trash_mode: Cell<bool>,
    rubberband_base: RefCell<Option<gtk::Bitset>>,
    rubberband_gen: Cell<u64>,
    merging_selection: Cell<bool>,
    selection_anchor: Cell<Option<u32>>,
    grid_size: Cell<CardSize>,
    list_size: Cell<CardSize>,
    thumb_text_font_size: Cell<u16>,
    list_view: Cell<bool>,
    pane_size: Cell<(i32, i32)>,
    list_columns: RefCell<Vec<String>>,
    list_column_widths: RefCell<BTreeMap<String, i32>>,
    syncing_columns: Cell<bool>,
    width_save_gen: RefCell<HashMap<String, u64>>,
    icon_mode: RefCell<ItemIconMode>,
    default_item_icons: RefCell<BTreeMap<String, DefaultItemIcon>>,
    thumb_display_modes: RefCell<BTreeMap<String, ThumbDisplayMode>>,
    favorites: RefCell<FavoritesStore>,
    tag_icon_cache: RefCell<HashMap<String, (String, FavoriteIcon)>>,
    identicon_textures: RefCell<
        HashMap<(crate::model::identicon::Identicon, i32, u32), gdk::Texture>,
    >,
    thumbs: Rc<ThumbController>,
    bound_cards: RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    bound_name_rows: RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    active_scroller: RefCell<Option<glib::WeakRef<gtk::ScrolledWindow>>>,
    pending_vis_sync: Rc<Cell<bool>>,
    syncing_sort: Cell<bool>,
    pub(in crate::ui::items) can_page: Cell<bool>,
    page_check_wait: Cell<u8>,
}

impl Shared {
    fn schedule_page_check(&self) {
        let wait = if self.can_page.get() { 2 } else { 0 };
        self.page_check_wait.set(wait);
    }

    fn try_emit_next_page(&self, adjustment: &gtk::Adjustment) -> bool {
        let should_page = should_page_near_end(
            self.can_page.get(),
            adjustment.value(),
            adjustment.page_size(),
            adjustment.upper(),
        );
        if !should_page {
            return false;
        }
        self.can_page.set(false);
        self.page_check_wait.set(0);
        self.ctx.tx.emit(Msg::NextPage);
        true
    }

    fn try_page_active_scroller(&self) -> bool {
        let scroller = self
            .active_scroller
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade());
        let Some(scroller) = scroller else {
            return false;
        };
        self.try_emit_next_page(&scroller.vadjustment())
    }

    fn tick_page_check(&self) {
        let (next, ready) = step_page_check_wait(self.page_check_wait.get());
        self.page_check_wait.set(next);
        if ready {
            self.try_page_active_scroller();
        }
    }

    fn schedule_visible_sync(&self) {
        if self.pending_vis_sync.replace(true) {
            return;
        }
        let thumbs = self.thumbs.clone();
        let scroller_ref = self.active_scroller.borrow().clone();
        let pending = self.pending_vis_sync.clone();
        glib::idle_add_local_once(move || {
            pending.set(false);
            if let Some(scroller) = scroller_ref.and_then(|w| w.upgrade()) {
                thumbs.update_visible_range(&scroller);
            }
        });
    }

    fn track_bound(&self, kind: TrackKind, list_item: &gtk::ListItem) {
        let slot = match kind {
            TrackKind::None => return,
            TrackKind::Card => &self.bound_cards,
            TrackKind::NameRow => &self.bound_name_rows,
        };
        let mut list = slot.borrow_mut();
        list.retain(|w| w.upgrade().is_some_and(|cur| cur != *list_item));
        list.push(list_item.downgrade());
    }

    fn untrack_bound(&self, kind: TrackKind, list_item: &gtk::ListItem) {
        let slot = match kind {
            TrackKind::None => return,
            TrackKind::Card => &self.bound_cards,
            TrackKind::NameRow => &self.bound_name_rows,
        };
        slot.borrow_mut()
            .retain(|w| w.upgrade().is_some_and(|cur| cur != *list_item));
    }

    pub(in crate::ui::items) fn set_selection_drop_hover(&self, active: bool) {
        let selected = if active { self.selected() } else { Vec::new() };
        for slot in [&self.bound_cards, &self.bound_name_rows] {
            let mut list = slot.borrow_mut();
            list.retain(|weak| {
                let Some(li) = weak.upgrade() else {
                    return false;
                };
                if let Some(cell) = li.child() {
                    let hit = active
                        && current(&li)
                            .is_some_and(|item| selected.contains(&item.id));
                    set_class(&cell, "item-drop-group-active", hit);
                }
                true
            });
        }
    }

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
        let dragged: Vec<Item> =
            self.items().filter(|i| ids.contains(&i.id)).collect();
        let defs: Vec<DefDragItem> =
            dragged.iter().filter_map(def_drag_item).collect();
        if !defs.is_empty() && defs.len() == dragged.len() {
            let label = match defs.len() {
                1 => item_title(item),
                count => format!("{count} 件の定義"),
            };
            return (label, dnd::provider(Payload::DefItems(defs), &[]));
        }
        let label = match ids.len() {
            1 => item_title(item),
            count => format!("{count} 件のアイテム"),
        };
        let paths: Vec<_> = dragged.iter().filter_map(item_path).collect();
        (label, dnd::provider(Payload::Items(ids), &paths))
    }
}

fn def_drag_item(item: &Item) -> Option<DefDragItem> {
    match item.item_kind {
        ItemKind::Tag => {
            let tag = parse_tag_title(&definition_key(item))?;
            Some(DefDragItem::Tag { id: item.id, tag })
        }
        ItemKind::Type => Some(DefDragItem::Type {
            id: item.id,
            tag_type: TagType::from(definition_key(item)),
        }),
        _ => None,
    }
}

fn item_drop_target(item: &Item) -> DropItemTarget {
    match def_drag_item(item) {
        Some(DefDragItem::Tag { id, tag }) => {
            DropItemTarget::TagDef { id, tag }
        }
        Some(DefDragItem::Type { id, tag_type }) => {
            DropItemTarget::TypeDef { id, tag_type }
        }
        None => DropItemTarget::Normal(item.id),
    }
}

fn current(list_item: &gtk::ListItem) -> Option<Item> {
    let boxed = list_item.item().and_downcast::<glib::BoxedAnyObject>()?;
    let item = boxed.borrow::<Item>().clone();
    Some(item)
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
    let panel_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    panel_box.set_widget_name("item-icon-mode-panel");
    panel_box.add_css_class("item-icon-mode-panel");
    panel_box.set_size_request(240, -1);

    let heading = gtk::Label::new(Some("アイコン種類"));
    heading.add_css_class("dim-label");
    heading.set_halign(gtk::Align::Start);
    panel_box.append(&heading);

    let search = gtk::SearchEntry::new();
    search.set_widget_name("item-icon-mode-search");
    search.set_placeholder_text(Some("Type 名で絞り込み"));
    panel_box.append(&search);

    let list_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let choices = item_icon_mode_choices(&shared.ctx.db.all_type_names());
    let current = shared.icon_mode.borrow().clone();
    populate_icon_mode_rows(
        &list_box,
        &choices,
        &current,
        panel,
        &shared.ctx.tx,
        "",
    );

    let (lb, p_ref, tx_ref) =
        (list_box.clone(), panel.clone(), shared.ctx.tx.clone());
    search.connect_changed(move |entry| {
        populate_icon_mode_rows(
            &lb,
            &choices,
            &current,
            &p_ref,
            &tx_ref,
            &entry.text(),
        );
    });

    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_min_content_height(140);
    scroller.set_max_content_height(260);
    scroller.set_child(Some(&list_box));
    panel_box.append(&scroller);
    panel_box
}

fn displayed_icon_edit_target(
    shared: &Shared,
    item: &Item,
) -> (String, IconTarget, Option<String>) {
    let mode = shared.icon_mode.borrow().clone();
    if let Some(tag) =
        select_icon_tag(item, &mode, |t| shared.ctx.db.tag_rank(t))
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

fn append_icon_actions(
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
        open_icon_picker_for(&sh_ref.ctx, &anchor, &target, cur_sym.as_deref());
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
                (anchor_weak.clone(), panel.clone(), shared.ctx.tx.clone());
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
        let id_tab = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        id_tab.set_widget_name("item-id-tab");
        id_tab.add_css_class("item-id-tab");
        id_tab.set_halign(gtk::Align::Start);
        id_tab.set_valign(gtk::Align::Start);
        id_tab.set_visible(false);
        let (of_tab, tx_tab) = (list_item.clone(), shared.ctx.tx.clone());
        let tab_click = gtk::GestureClick::new();
        tab_click.set_button(gdk::BUTTON_PRIMARY);
        tab_click.connect_pressed(|gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
        });
        tab_click.connect_released(move |_, _, _, _| {
            let Some(item) = current(&of_tab) else {
                return;
            };
            if let Some(text) = format_item_id_copy_text(&[item]) {
                tx_tab.emit(Msg::CopyText(text));
            }
        });
        id_tab.add_controller(tab_click);
        overlay.add_overlay(&id_tab);
        let cb = make_trash_checkbox(
            false,
            false,
            gtk::Align::End,
            gtk::Align::Start,
            true,
        );
        overlay.add_overlay(&cb);
        overlay.upcast()
    } else {
        let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        box_.append(&content);
        box_.upcast()
    };
    cell.add_css_class("item-drop-cell");
    list_item.set_child(Some(&cell));
    let (of, tx) = (list_item.clone(), &shared.ctx.tx);
    let (of_hover, shared_hover) = (list_item.clone(), shared.clone());
    dnd::drop_target_with_hover(
        &cell,
        tx,
        move || match current(&of) {
            Some(item) => Zone::Item(item_drop_target(&item)),
            None => Zone::Center,
        },
        move |entering, _| {
            if !entering {
                shared_hover.set_selection_drop_hover(false);
                dnd::preview_active_badge(None);
                return;
            }
            let Some(item) = current(&of_hover) else {
                return;
            };
            let selected = shared_hover.selected();
            if selected.len() > 1 && selected.contains(&item.id) {
                shared_hover.set_selection_drop_hover(true);
                return;
            }
            let is_item_drag = matches!(
                dnd::active_drag().as_ref(),
                Some(Payload::Items(_) | Payload::StagedItems(_, _))
            );
            if is_item_drag && is_dir(&item) {
                let text = format!("{} へ移動 / コピー", item_title(&item));
                dnd::preview_active_badge(Some(&text));
            }
        },
    );
    let (of, targets, anchor_weak) =
        (list_item.clone(), shared.clone(), cell.downgrade());
    context_menu(&cell, &shared.ctx, move |panel, tx| {
        if dnd::is_drag_blocked() {
            return None;
        }
        let item = current(&of)?;
        let ids = targets.drag_targets(item.id);
        let menu = if ids.len() == 1 && item.item_kind == ItemKind::Tag {
            if let Some(tag) = parse_tag_title(&definition_key(&item)) {
                build_tag_menu(panel, tx, tag, Origin::Library, false)
            } else {
                gtk::Box::new(gtk::Orientation::Vertical, 4)
            }
        } else if ids.len() == 1 && item.item_kind == ItemKind::Type {
            let tag_type = TagType::from(definition_key(&item));
            build_type_menu(panel, tx, tag_type)
        } else {
            gtk::Box::new(gtk::Orientation::Vertical, 4)
        };
        append_icon_actions(&menu, &item, &anchor_weak, panel, &targets);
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

fn sync_item_card_id_tab(
    cell: Option<&gtk::Widget>,
    item: &Item,
    size: CardSize,
) {
    let Some(overlay) = cell.and_then(|c| c.downcast_ref::<gtk::Overlay>())
    else {
        return;
    };
    let mut tab = None;
    let mut child = overlay.first_child();
    while let Some(w) = child {
        if w.widget_name() == "item-id-tab" {
            tab = w.downcast::<gtk::Box>().ok();
            break;
        }
        child = w.next_sibling();
    }
    let Some(id_tab) = tab else {
        return;
    };
    clear(&id_tab);
    let icon_px = if size == CardSize::IconSmall { 12 } else { 14 };
    let badge = item_card_tab_content(item, icon_px);
    let stored = item.id.is_stored();
    id_tab.append(&badge);
    id_tab.set_tooltip_text(
        format_item_id_tooltip(std::slice::from_ref(item)).as_deref(),
    );
    set_class(&id_tab, "item-id-tab-volatile", !stored);
    set_class(&id_tab, "item-id-tab-small", size == CardSize::IconSmall);
    id_tab.set_visible(true);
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
    track: TrackKind,
    fill: impl Fn(&gtk::Box, &Item, u32, bool, bool) + 'static,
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
        let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let cell = list_item.child();
        let content = cell.as_ref().and_then(|c| c.first_child());
        let content = content.and_downcast::<gtk::Box>();
        let item = current(list_item);
        let trash = bind_shared.trash_mode.get();
        let checked = list_item.is_selected();
        let pos = list_item.position();
        sync_overlay_checkbox(cell.as_ref(), trash, checked);
        bind_shared.track_bound(track, list_item);
        if let (Some(content), Some(item)) = (content, item) {
            content.set_widget_name(&item.id.to_string());
            clear(&content);
            fill(&content, &item, pos, trash, checked);
            if track == TrackKind::Card {
                sync_item_card_id_tab(
                    cell.as_ref(),
                    &item,
                    bind_shared.grid_size.get(),
                );
            }
        }
    });
    let unbind_shared = shared.clone();
    factory.connect_unbind(move |_, object| {
        let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        unbind_shared.untrack_bound(track, list_item);
        let pos = list_item.position();
        let should_unbind = match track {
            TrackKind::Card => !unbind_shared.list_view.get(),
            TrackKind::NameRow => unbind_shared.list_view.get(),
            TrackKind::None => false,
        };
        if should_unbind {
            unbind_shared.thumbs.unbind_thumb(pos);
        }
    });
    factory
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
        let (panel, tx) = (sh.ctx.panel.clone(), sh.ctx.tx.clone());
        btn.connect_clicked(move |_| {
            panel.close();
            tx.emit(Msg::SetListColumnWidth(col_id.clone(), None));
        });
        menu.append(&btn);
        sh.ctx.panel.open(&col_view, x, y, &menu);
    });
    column.add_controller(click);
}

fn build_columns_header_button(shared: &Rc<Shared>) -> gtk::Button {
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
        let panel_box =
            view_menu::build_columns_panel(&cols, has_custom, &sh.ctx);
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
        TrackKind::None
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
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_halign(gtk::Align::Start);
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

fn apply_columns(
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
    if let Some((col, order)) = restored {
        column.sort_by_column(Some(&col), order);
    }
    shared.syncing_columns.set(false);
    shared.syncing_sort.set(false);
}

fn init_columns(column: &gtk::ColumnView, shared: &Rc<Shared>, tx: &super::Tx) {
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

fn step_page_check_wait(wait: u8) -> (u8, bool) {
    match wait {
        0 => (0, false),
        1 => (0, true),
        n => (n - 1, false),
    }
}

fn should_handle_scroller_page(is_list: bool, active_list_view: bool) -> bool {
    is_list == active_list_view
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
    is_list: bool,
    shared: &Rc<Shared>,
) {
    let weak = Rc::downgrade(shared);
    let check = move |adjustment: &gtk::Adjustment| {
        let Some(sh) = weak.upgrade() else {
            return;
        };
        if !should_handle_scroller_page(is_list, sh.list_view.get()) {
            return;
        }
        sh.try_emit_next_page(adjustment);
    };
    scroller.vadjustment().connect_value_changed(check.clone());
    scroller.vadjustment().connect_changed(check);
}

fn list_page(
    view: &impl IsA<gtk::Widget>,
    is_list: bool,
    shared: &Rc<Shared>,
) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.set_child(Some(view));
    page_near_end(&scroller, is_list, shared);
    scroller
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

pub(in crate::ui::items) type OpenOverridesSync =
    Rc<dyn Fn(&BTreeMap<String, OpenAppPref>)>;

pub struct Items {
    pub root: gtk::Box,
    pub(in crate::ui::items) shared: Rc<Shared>,
    grid: gtk::GridView,
    column: gtk::ColumnView,
    grid_scroller: gtk::ScrolledWindow,
    column_scroller: gtk::ScrolledWindow,
    column_page: gtk::Overlay,
    view_menu: Rc<ViewMenu>,
    pub stack: gtk::Stack,
    shift_cursor: TrashShiftCursor,
    pub(in crate::ui::items) preview_bar: gtk::Box,
    preview_icon: gtk::Box,
    preview_confirm: gtk::Button,
    preview_detail: gtk::Label,
    create: gtk::Button,
    missing: Rc<RefCell<Option<TypedTag>>>,
    pub(in crate::ui::items) dimmer: gtk::Overlay,
    pub(in crate::ui::items) focus_shell: gtk::Overlay,
    pub(in crate::ui::items) card: gtk::Box,
    pub(in crate::ui::items) focus_id_tab: gtk::Box,
    pub(in crate::ui::items) focus_id_copy: Rc<RefCell<Option<String>>>,
    pub(in crate::ui::items) nav_prev: gtk::Button,
    pub(in crate::ui::items) nav_next: gtk::Button,
    pub(in crate::ui::items) preview_modes:
        RefCell<BTreeMap<String, FocusPreviewMode>>,
    pub(in crate::ui::items) preview_enabled: RefCell<BTreeMap<String, bool>>,
    pub(in crate::ui::items) text_font_size: Rc<Cell<u16>>,
    pub(in crate::ui::items) focus_nav: Rc<Cell<Option<FocusNav>>>,
    pub(in crate::ui::items) open_app_overrides:
        Rc<RefCell<BTreeMap<String, OpenAppPref>>>,
    pub(in crate::ui::items) open_split_sync:
        Rc<RefCell<Option<OpenOverridesSync>>>,
    pub(in crate::ui::items) open_menu_sync:
        Rc<RefCell<Option<OpenOverridesSync>>>,
    pub(in crate::ui::items) edit_request: RefCell<Option<InlineEditRequest>>,
    pub(in crate::ui::items) edit_generation: Cell<u64>,
    pub(in crate::ui::items) active_editor: RefCell<Option<ActiveTextEditor>>,
    pub(in crate::ui::items) focused: RefCell<FocusRenderState>,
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

fn handle_at(
    gesture: &gtk::GestureClick,
    x: f64,
    y: f64,
) -> Option<Option<gtk::Widget>> {
    let picked = gesture.widget()?.pick(x, y, gtk::PickFlags::DEFAULT)?;
    let is_chrome = |widget: &gtk::Widget| {
        ["header", "scrollbar"].contains(&widget.css_name().as_str())
            || widget.widget_name() == "items-columns-btn"
    };
    let is_tag = |widget: &gtk::Widget| {
        widget.has_css_class("tag-chip")
            || widget.has_css_class("tag-chip-forbidden")
            || widget.has_css_class("card-tag-icon")
            || widget.has_css_class("item-id-tab")
    };
    if ancestor(&picked, is_chrome).is_some()
        || ancestor(&picked, is_tag).is_some()
    {
        return None;
    }
    Some(handle_for_widget(&picked))
}

// A press decides between dragging and rubberband selection by its position:
// on a drag handle without Ctrl the item is dragged, anywhere else the
// rubberband runs. GTK would otherwise start both from the same press.
fn route_presses(stack: &gtk::Stack, items: &Items) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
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
        let state = gesture.current_event_state();
        let clicked = item_at_handle(&shared, handle);
        gesture.set_state(gtk::EventSequenceState::Claimed);
        shared.ctx.tx.emit(match clicked {
            Some(item) => Msg::ClickItem {
                id: item.id,
                ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
                shift: state.contains(gdk::ModifierType::SHIFT_MASK),
            },
            None => Msg::ClickBackground,
        });
    });
    stack.add_controller(click);
    let secondary = gtk::GestureClick::new();
    secondary.set_button(gdk::BUTTON_SECONDARY);
    secondary.set_propagation_phase(gtk::PropagationPhase::Capture);
    let shared_sec = items.shared.clone();
    secondary.connect_pressed(move |gesture, _, x, y| {
        if shared_sec.trash_mode.get() {
            return;
        }
        if matches!(handle_at(gesture, x, y), Some(None)) {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            shared_sec.ctx.tx.emit(Msg::OpenCreateMenu { x, y });
        }
    });
    stack.add_controller(secondary);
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

fn apply_grid_layout(grid: &gtk::GridView, shared: &Shared) {
    let (pw, ph) = shared.pane_size.get();
    let layout = compute_grid_layout(shared.grid_size.get(), pw, ph);
    grid.set_min_columns(layout.min_columns);
    grid.set_max_columns(layout.max_columns);
}

fn rebind_list_items(
    list: &RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    shared: &Shared,
    fill: impl Fn(&gtk::Box, &Item, u32, bool, bool),
) {
    let items: Vec<gtk::ListItem> = {
        let mut refs = list.borrow_mut();
        refs.retain(|w| w.upgrade().is_some());
        refs.iter().filter_map(|w| w.upgrade()).collect()
    };
    let trash = shared.trash_mode.get();
    for list_item in items {
        let Some(item) = current(&list_item) else {
            continue;
        };
        let cell = list_item.child();
        let content = cell.as_ref().and_then(|c| c.first_child());
        let Some(content) = content.and_downcast::<gtk::Box>() else {
            continue;
        };
        let pos = list_item.position();
        let checked = list_item.is_selected();
        clear(&content);
        fill(&content, &item, pos, trash, checked);
    }
}

fn refresh_bound_cards(shared: &Shared) {
    let size = shared.grid_size.get();
    rebind_list_items(&shared.bound_cards, shared, |card, item, pos, _, _| {
        fill_card(shared, card, item, pos);
        let cell = card.parent();
        sync_item_card_id_tab(cell.as_ref(), item, size);
    });
}

fn refresh_bound_name_rows(shared: &Shared) {
    rebind_list_items(
        &shared.bound_name_rows,
        shared,
        |row, item, pos, trash, checked| {
            fill_name(shared, row, item, pos, trash, checked);
        },
    );
}

fn wire_scroller_events(
    scroller: &gtk::ScrolledWindow,
    is_list: bool,
    shared: &Rc<Shared>,
) {
    let (sh, sc) = (shared.clone(), scroller.clone());
    scroller.vadjustment().connect_value_changed(move |_| {
        if sh.list_view.get() != is_list {
            return;
        }
        sh.thumbs.update_visible_range(&sc);
    });
}

fn wheel_zoom_delta(dy: f64) -> i32 {
    if dy < 0.0 {
        1
    } else if dy > 0.0 {
        -1
    } else {
        0
    }
}

fn step_card_size_by_wheel(
    shared: &Shared,
    stack: &gtk::Stack,
    grid: &gtk::GridView,
    grid_scroller: &gtk::ScrolledWindow,
    column_scroller: &gtk::ScrolledWindow,
    column_page: &gtk::Overlay,
    view_menu: &ViewMenu,
    delta: i32,
) -> bool {
    let prev_list = shared.list_view.get();
    let Some((next_list, next_size)) = step_view_and_size(
        prev_list,
        shared.grid_size.get(),
        shared.list_size.get(),
        delta,
    ) else {
        return false;
    };
    let mode_changed = next_list != prev_list;
    shared.list_view.set(next_list);
    if next_list {
        shared.list_size.set(next_size);
    } else {
        shared.grid_size.set(next_size);
        apply_grid_layout(grid, shared);
    }
    if mode_changed {
        let scroller = if next_list {
            column_scroller
        } else {
            grid_scroller
        };
        *shared.active_scroller.borrow_mut() = Some(scroller.downgrade());
        if next_list {
            stack.set_visible_child(column_page);
        } else {
            stack.set_visible_child(grid_scroller);
        }
        shared.ctx.tx.emit(Msg::ToggleView);
    }
    shared.thumbs.reset_generation();
    if next_list {
        refresh_bound_name_rows(shared);
        shared.ctx.tx.emit(Msg::SetListCardSize(next_size));
    } else {
        refresh_bound_cards(shared);
        shared.ctx.tx.emit(Msg::SetGridCardSize(next_size));
    }
    view_menu.sync(
        next_list,
        shared.grid_size.get(),
        shared.list_size.get(),
        &shared.list_columns.borrow(),
        shared.thumb_text_font_size.get(),
    );
    shared.schedule_visible_sync();
    shared.schedule_page_check();
    true
}

fn wire_ctrl_wheel_zoom(
    stack: &gtk::Stack,
    shared: &Rc<Shared>,
    grid: &gtk::GridView,
    grid_scroller: &gtk::ScrolledWindow,
    column_scroller: &gtk::ScrolledWindow,
    column_page: &gtk::Overlay,
    view_menu: &Rc<ViewMenu>,
) {
    let scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (st, sh, g, gs, cs, cp, vm) = (
        stack.clone(),
        shared.clone(),
        grid.clone(),
        grid_scroller.clone(),
        column_scroller.clone(),
        column_page.clone(),
        view_menu.clone(),
    );
    scroll.connect_scroll(move |ec, _, dy| {
        if !ec
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK)
        {
            return glib::Propagation::Proceed;
        }
        step_card_size_by_wheel(
            &sh,
            &st,
            &g,
            &gs,
            &cs,
            &cp,
            &vm,
            wheel_zoom_delta(dy),
        );
        glib::Propagation::Stop
    });
    stack.add_controller(scroll);
}

fn watch_pane_resize(
    overlay: &gtk::Overlay,
    grid: &gtk::GridView,
    shared: &Rc<Shared>,
) {
    let (ov_w, g_w, sh_w) =
        (overlay.downgrade(), grid.downgrade(), Rc::downgrade(shared));
    overlay.add_tick_callback(move |_, _| {
        let (Some(ov), Some(grid), Some(sh)) =
            (ov_w.upgrade(), g_w.upgrade(), sh_w.upgrade())
        else {
            return glib::ControlFlow::Break;
        };
        let (w, h) = (ov.width(), ov.height());
        if w <= 0 || h <= 0 || (w, h) == sh.pane_size.get() {
            sh.tick_page_check();
            return glib::ControlFlow::Continue;
        }
        sh.pane_size.set((w, h));
        apply_grid_layout(&grid, &sh);
        let in_list = sh.list_view.get();
        let thumb_active = if in_list {
            sh.list_size.get().clamp_for_list().is_thumbnail()
        } else {
            sh.grid_size.get().is_thumbnail()
        };
        if thumb_active {
            sh.thumbs.reset_generation();
            if in_list {
                refresh_bound_name_rows(&sh);
            } else {
                refresh_bound_cards(&sh);
            }
            sh.schedule_visible_sync();
        }
        sh.schedule_page_check();
        glib::ControlFlow::Continue
    });
}

impl Items {
    pub fn new(ctx: &Ctx) -> Self {
        let tx = &ctx.tx;
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::MultiSelection::new(Some(store.clone()));
        let thumbs = ThumbController::new();
        let shared = Rc::new(Shared {
            ctx: ctx.clone(),
            store,
            selection: selection.clone(),
            trash_mode: Cell::new(false),
            rubberband_base: RefCell::new(None),
            rubberband_gen: Cell::new(0),
            merging_selection: Cell::new(false),
            selection_anchor: Cell::new(None),
            grid_size: Cell::new(CardSize::default()),
            list_size: Cell::new(CardSize::default()),
            thumb_text_font_size: Cell::new(THUMB_TEXT_FONT_SIZE_DEFAULT),
            list_view: Cell::new(false),
            pane_size: Cell::new((860, 620)),
            list_columns: RefCell::new(default_list_columns()),
            list_column_widths: RefCell::new(BTreeMap::new()),
            syncing_columns: Cell::new(false),
            width_save_gen: RefCell::new(HashMap::new()),
            icon_mode: RefCell::new(ItemIconMode::default()),
            default_item_icons: RefCell::new(BTreeMap::new()),
            thumb_display_modes: RefCell::new(BTreeMap::new()),
            favorites: RefCell::new(FavoritesStore::default()),
            tag_icon_cache: RefCell::new(HashMap::new()),
            identicon_textures: RefCell::new(HashMap::new()),
            thumbs,
            bound_cards: RefCell::new(Vec::new()),
            bound_name_rows: RefCell::new(Vec::new()),
            active_scroller: RefCell::new(None),
            pending_vis_sync: Rc::new(Cell::new(false)),
            syncing_sort: Cell::new(false),
            can_page: Cell::new(false),
            page_check_wait: Cell::new(0),
        });
        let shared_drag = Rc::downgrade(&shared);
        dnd::on_active_drag_changed(move |payload| {
            let Some(sh) = shared_drag.upgrade() else {
                return false;
            };
            if payload.is_none() {
                sh.set_selection_drop_hover(false);
            }
            true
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
        let card_shared = shared.clone();
        let cards = factory(
            &shared,
            "item-card",
            true,
            TrackKind::Card,
            move |card, item, pos, _, _| {
                card.set_orientation(gtk::Orientation::Vertical);
                card.set_hexpand(true);
                fill_card(&card_shared, card, item, pos);
            },
        );
        let grid = gtk::GridView::new(Some(selection.clone()), Some(cards));
        grid.set_widget_name("items-grid-view");
        grid.add_css_class("items-grid");
        apply_grid_layout(&grid, &shared);
        let column = gtk::ColumnView::new(Some(selection));
        column.set_widget_name("items-column-view");
        init_columns(&column, &shared, tx);

        let grid_scroller = list_page(&grid, false, &shared);
        let column_scroller = list_page(&column, true, &shared);
        let column_page = gtk::Overlay::new();
        column_page.set_child(Some(&column_scroller));
        let columns_btn = build_columns_header_button(&shared);
        column_page.add_overlay(&columns_btn);
        *shared.active_scroller.borrow_mut() = Some(grid_scroller.downgrade());

        let stack = gtk::Stack::new();
        stack.set_widget_name("items-view-stack");
        stack.add_child(&grid_scroller);
        stack.add_child(&column_page);
        dnd::drop_target(&stack, tx, || Zone::Center);
        dnd::file_target(&stack, tx);

        let view_menu = Rc::new(ViewMenu::new(ctx));
        view_menu.sync(
            false,
            CardSize::default(),
            CardSize::default(),
            &default_list_columns(),
            THUMB_TEXT_FONT_SIZE_DEFAULT,
        );
        wire_scroller_events(&grid_scroller, false, &shared);
        wire_scroller_events(&column_scroller, true, &shared);
        wire_ctrl_wheel_zoom(
            &stack,
            &shared,
            &grid,
            &grid_scroller,
            &column_scroller,
            &column_page,
            &view_menu,
        );

        let overlay = gtk::Overlay::new();
        overlay.set_vexpand(true);
        overlay.set_child(Some(&stack));
        let focus_nav = Rc::new(Cell::default());
        let (
            dimmer,
            focus_shell,
            card,
            focus_id_tab,
            focus_id_copy,
            nav_prev,
            nav_next,
        ) = focus_layer(&overlay, tx, &focus_nav);
        watch_pane_resize(&overlay, &grid, &shared);
        let shift_cursor =
            TrashShiftCursor::new(&stack, &grid, &column, &shared);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 2);
        root.set_hexpand(true);
        root.set_margin_top(2);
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
        root.append(&view_menu.bar);
        root.append(&overlay);
        let items = Self {
            root,
            shared,
            grid,
            column,
            grid_scroller,
            column_scroller,
            column_page,
            view_menu,
            stack,
            shift_cursor,
            preview_bar,
            preview_icon,
            preview_confirm,
            preview_detail,
            create,
            missing,
            dimmer,
            focus_shell,
            card,
            focus_id_tab,
            focus_id_copy,
            nav_prev,
            nav_next,
            preview_modes: RefCell::default(),
            preview_enabled: RefCell::default(),
            text_font_size: Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT)),
            focus_nav,
            open_app_overrides: Rc::default(),
            open_split_sync: Rc::default(),
            open_menu_sync: Rc::default(),
            edit_request: RefCell::default(),
            edit_generation: Cell::new(0),
            active_editor: RefCell::default(),
            focused: RefCell::default(),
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
        self.shared.can_page.set(false);
        self.shared.page_check_wait.set(0);
        let store = &self.shared.store;
        let shown_len = store.n_items() as usize;
        let same = same_prefix_in_store(store, items);
        if same < shown_len {
            self.shared.thumbs.reset_generation();
        }
        let tail: Vec<glib::BoxedAnyObject> = items[same..]
            .iter()
            .cloned()
            .map(glib::BoxedAnyObject::new)
            .collect();
        store.splice(same as u32, (shown_len - same) as u32, &tail);
        self.shared.can_page.set(has_more);
        self.shared.schedule_page_check();
        self.shared.schedule_visible_sync();
    }

    fn sync_view_menu(&self) {
        let list_view = self.shared.list_view.get();
        self.view_menu.sync(
            list_view,
            self.shared.grid_size.get(),
            self.shared.list_size.get(),
            &self.shared.list_columns.borrow(),
            self.shared.thumb_text_font_size.get(),
        );
    }

    pub fn set_view_menu_collapsed(&self, collapsed: bool) {
        self.view_menu.set_collapsed(collapsed);
    }

    #[cfg(test)]
    pub(crate) fn step_size_by_wheel(&self, delta: i32) -> bool {
        step_card_size_by_wheel(
            &self.shared,
            &self.stack,
            &self.grid,
            &self.grid_scroller,
            &self.column_scroller,
            &self.column_page,
            &self.view_menu,
            delta,
        )
    }

    pub fn set_grid_size(&self, size: CardSize) {
        if self.shared.grid_size.get() == size {
            return;
        }
        self.shared.grid_size.set(size);
        apply_grid_layout(&self.grid, &self.shared);
        if !self.shared.list_view.get() {
            self.shared.thumbs.reset_generation();
        }
        refresh_bound_cards(&self.shared);
        self.sync_view_menu();
        self.shared.schedule_visible_sync();
        self.shared.schedule_page_check();
    }

    pub fn set_list_size(&self, size: CardSize) {
        let clamped = size.clamp_for_list();
        if self.shared.list_size.get() == clamped {
            return;
        }
        self.shared.list_size.set(clamped);
        if self.shared.list_view.get() {
            self.shared.thumbs.reset_generation();
        }
        refresh_bound_name_rows(&self.shared);
        self.sync_view_menu();
        self.shared.schedule_visible_sync();
        self.shared.schedule_page_check();
    }

    pub fn set_list_columns(&self, cols: &[String]) {
        let norm = normalize_list_columns(cols);
        if norm == *self.shared.list_columns.borrow() {
            return;
        }
        *self.shared.list_columns.borrow_mut() = norm.clone();
        if self.shared.list_view.get() {
            self.shared.thumbs.reset_generation();
        }
        apply_columns(&self.column, &self.shared, &norm);
        self.sync_view_menu();
        self.shared.schedule_visible_sync();
    }

    pub fn set_list_column_widths(&self, widths: &BTreeMap<String, i32>) {
        let norm = normalize_list_column_widths(widths);
        if norm == *self.shared.list_column_widths.borrow() {
            return;
        }
        self.shared.width_save_gen.borrow_mut().clear();
        *self.shared.list_column_widths.borrow_mut() = norm.clone();
        self.shared.syncing_columns.set(true);
        let cols = self.column.columns();
        for idx in 0..cols.n_items() {
            let Some(col) =
                cols.item(idx).and_downcast::<gtk::ColumnViewColumn>()
            else {
                continue;
            };
            let Some(id) = col.id() else {
                continue;
            };
            let target = resolve_list_column_width(&id, &norm);
            if col.fixed_width() != target {
                col.set_fixed_width(target);
            }
        }
        self.shared.syncing_columns.set(false);
    }

    pub fn set_icon_mode(&self, mode: ItemIconMode) {
        let norm = mode.normalized();
        if norm == *self.shared.icon_mode.borrow() {
            return;
        }
        *self.shared.icon_mode.borrow_mut() = norm;
        refresh_bound_cards(&self.shared);
        refresh_bound_name_rows(&self.shared);
    }

    pub fn set_default_item_icons(
        &self,
        icons: &BTreeMap<String, DefaultItemIcon>,
    ) {
        if *self.shared.default_item_icons.borrow() == *icons {
            return;
        }
        *self.shared.default_item_icons.borrow_mut() = icons.clone();
        refresh_bound_cards(&self.shared);
        refresh_bound_name_rows(&self.shared);
    }

    pub fn set_thumb_display_modes(
        &self,
        modes: &BTreeMap<String, ThumbDisplayMode>,
    ) {
        if *self.shared.thumb_display_modes.borrow() == *modes {
            return;
        }
        *self.shared.thumb_display_modes.borrow_mut() = modes.clone();
        self.shared.thumbs.reset_generation();
        refresh_bound_cards(&self.shared);
        refresh_bound_name_rows(&self.shared);
        self.shared.schedule_visible_sync();
    }

    pub fn set_thumb_text_font_size(&self, size: u16) {
        let clamped = clamp_thumb_text_font_size(size);
        if self.shared.thumb_text_font_size.get() == clamped {
            return;
        }
        self.shared.thumb_text_font_size.set(clamped);
        self.shared.thumbs.set_text_font_size(clamped);
        refresh_bound_cards(&self.shared);
        refresh_bound_name_rows(&self.shared);
        self.sync_view_menu();
    }

    pub fn set_favorites(&self, store: &FavoritesStore) {
        if store.icons == self.shared.favorites.borrow().icons {
            return;
        }
        *self.shared.favorites.borrow_mut() = store.clone();
        self.shared.tag_icon_cache.borrow_mut().clear();
        refresh_bound_cards(&self.shared);
        refresh_bound_name_rows(&self.shared);
    }

    pub fn item_main_icon_widget(
        &self,
        item: &Item,
        pixel_size: i32,
    ) -> gtk::Widget {
        build_item_icon(&self.shared, &self.root, item, pixel_size)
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
            self.shared.selection_anchor.set(Some(position));
        }
    }

    pub fn select_only(&self, position: u32) {
        self.shared.clear_rubberband_base();
        self.shared.selection.select_item(position, true);
        self.shared.selection_anchor.set(Some(position));
    }

    pub fn select_range_to(&self, position: u32) {
        self.shared.clear_rubberband_base();
        let anchor = self
            .shared
            .selection_anchor
            .get()
            .or_else(|| {
                let chosen = self.shared.selection.selection();
                (!chosen.is_empty()).then(|| chosen.nth(0))
            })
            .unwrap_or(position);
        let lo = anchor.min(position);
        let hi = anchor.max(position);
        self.shared.selection.select_range(lo, hi - lo + 1, false);
    }

    pub fn select_ids_add(&self, ids: &[ItemId]) -> usize {
        self.shared.clear_rubberband_base();
        let mut added = 0usize;
        let mut first_pos = None;
        for (pos, item) in self.shared.items().enumerate() {
            if ids.contains(&item.id) {
                let pos_u32 = pos as u32;
                self.shared.selection.select_item(pos_u32, false);
                first_pos.get_or_insert(pos_u32);
                added += 1;
            }
        }
        if self.shared.selection_anchor.get().is_none() {
            self.shared.selection_anchor.set(first_pos);
        }
        added
    }

    pub fn clear_selection(&self) {
        self.shared.clear_rubberband_base();
        self.shared.selection_anchor.set(None);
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
        let prev = self.shared.trash_mode.replace(trash_mode);
        if !trash_mode {
            self.shared.clear_rubberband_base();
        }
        self.shift_cursor.sync();
        set_class(&self.stack, "trash-mode", trash_mode);
        if !trash_mode && !prev {
            return;
        }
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
        let mode_changed = self.shared.list_view.get() != list_view;
        self.shared.list_view.set(list_view);
        let scroller = if list_view {
            &self.column_scroller
        } else {
            &self.grid_scroller
        };
        *self.shared.active_scroller.borrow_mut() = Some(scroller.downgrade());
        if list_view {
            self.stack.set_visible_child(&self.column_page);
        } else {
            self.stack.set_visible_child(&self.grid_scroller);
        }
        if mode_changed {
            self.shared.thumbs.reset_generation();
            if list_view {
                refresh_bound_name_rows(&self.shared);
            } else {
                refresh_bound_cards(&self.shared);
            }
            self.shared.schedule_visible_sync();
            self.shared.schedule_page_check();
        }
        self.sync_view_menu();
        self.sync_trash_checkboxes(trash_mode);
        self.show_focus(focused, stage_pin);
        self.create.set_visible(missing.is_some());
        if let Some(tag) = &missing {
            self.create
                .set_label(&format!("＋ タグ '{tag}' を作成する"));
        }
        self.missing.replace(missing);
    }
}
