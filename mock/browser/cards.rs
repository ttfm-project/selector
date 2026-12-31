use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::{Item, TagType, TypedTag};

use super::menus::append_icon_actions;
use super::prefs::{
    card_display_tags, compute_grid_layout, compute_list_thumb_size,
    list_label_max_lines, resolve_default_item_icon, select_icon_tag,
    thumb_display_mode_for, CardSize, DefaultItemIcon, DefaultItemKind,
    ThumbDisplayMode,
};
use super::state::{current, item_drop_target, Shared, TrackKind, HANDLE};
use super::thumbnail::{thumb_source_for, ThumbSource};
use crate::app::Msg;
use crate::domain::tags::{
    definition_key, effective_def_kind, format_tag_display, is_dir, item_title,
    parse_tag_title, registerable_volatile_def, tag_text, DefItemKind,
};
use crate::focus::model::{format_item_id_copy_text, format_item_id_tooltip};
use crate::kit::dnd::{self, Origin, Payload, Zone};
use crate::kit::identicon::{
    always_icon_tag_widget_for_text, favorite_icon_widget, identicon_texture,
    item_card_tab_content,
};
use crate::kit::{
    build_tag_menu, build_type_menu, clear, context_menu, set_class, tag_menu,
    UiShell,
};
use crate::navigation::favorites::FavoriteIcon;

pub(in crate::browser) fn crisp_identicon_sizes(
    requested: i32,
    scale: i32,
) -> (i32, i32) {
    let display_px = (requested / 5).max(1) * 5;
    let tex_px = display_px * scale.max(1);
    (display_px, tex_px)
}

fn wire_tag_chip(
    chip: &impl IsA<gtk::Widget>,
    shell: &UiShell,
    tag: &TypedTag,
    origin: Origin,
) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let (tx, staged) = (shell.tx.clone(), tag.clone());
    click.connect_pressed(move |_, _, _, _| {
        tx.emit(Msg::StageTempTags(vec![staged.clone()]));
    });
    chip.add_controller(click);
    tag_menu(chip, shell, tag.clone(), origin, false);
}

pub(in crate::browser) fn make_trash_checkbox(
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

pub(in crate::browser) fn build_item_icon(
    shared: &Shared,
    host: &gtk::Box,
    item: &Item,
    pixel_size: i32,
) -> gtk::Widget {
    let mode = shared.icon_mode.borrow().clone();
    let fav_icon = if let Some(tag) =
        select_icon_tag(item, &mode, |t| shared.catalog.tag_rank(t))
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
        crate::kit::style::tag_palette().neutral_fg,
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
    let fg = crate::kit::style::tag_palette().neutral_fg;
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
        wire_tag_chip(&chip, &shared.shell, tag, Origin::Library);
        row.append(&chip);
    }
    card.append(&row);
}

fn build_card_title(item: &Item) -> gtk::Widget {
    let title_text = item_title(item);
    if let Some(row) =
        always_icon_tag_widget_for_text(&title_text, gtk::Align::Center)
    {
        row.set_widget_name("item-card-title");
        row.set_tooltip_text(Some(&title_text));
        return row.upcast();
    }
    let title = gtk::Label::new(Some(&title_text));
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

pub(in crate::browser) fn fill_card(
    shared: &Shared,
    card: &gtk::Box,
    item: &Item,
    pos: u32,
) {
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

pub(in crate::browser) fn fill_media(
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
        thumb_box.set_halign(gtk::Align::Center);
        thumb_box.set_valign(gtk::Align::Center);
        thumb_box.set_hexpand(true);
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
        icon.set_hexpand(true);
        row.append(&icon);
    }
}

pub(in crate::browser) fn fill_name(
    shared: &Shared,
    row: &gtk::Box,
    item: &Item,
) {
    let title_text = item_title(item);
    if let Some(icon_row) =
        always_icon_tag_widget_for_text(&title_text, gtk::Align::Start)
    {
        icon_row.set_hexpand(true);
        icon_row.set_tooltip_text(Some(&title_text));
        row.append(&icon_row);
        return;
    }
    let size = shared.list_size.get().clamp_for_list();
    let label = gtk::Label::new(Some(&title_text));
    let (pane_w, pane_h) = shared.pane_size.get();
    let max_lines = list_label_max_lines(size, pane_w, pane_h);
    label.set_valign(gtk::Align::Center);
    label.set_hexpand(true);
    label.set_xalign(0.0);
    super::columns::configure_list_label(&label, max_lines, true);
    row.append(&label);
}

fn setup_cell(
    list_item: &gtk::ListItem,
    shared: &Rc<Shared>,
    class: &str,
    handle: bool,
    track: TrackKind,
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
        let (of_tab, tx_tab) = (list_item.downgrade(), shared.shell.tx.clone());
        let tab_click = gtk::GestureClick::new();
        tab_click.set_button(gdk::BUTTON_PRIMARY);
        tab_click.connect_pressed(|gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
        });
        tab_click.connect_released(move |_, _, _, _| {
            let Some(item) = of_tab.upgrade().and_then(|li| current(&li))
            else {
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
        box_.set_hexpand(true);
        box_.set_vexpand(true);
        if handle {
            content.set_hexpand(true);
            content.set_vexpand(true);
            content.set_halign(gtk::Align::Fill);
            content.set_valign(gtk::Align::Fill);
        }
        box_.append(&content);
        box_.upcast()
    };
    cell.add_css_class("item-drop-cell");
    list_item.set_child(Some(&cell));
    let (of, tx) = (list_item.downgrade(), &shared.shell.tx);
    let (of_hover, shared_hover) =
        (list_item.downgrade(), Rc::downgrade(shared));
    dnd::drop_target_with_hover(
        &cell,
        tx,
        move || match of.upgrade().and_then(|li| current(&li)) {
            Some(item) => Zone::Item(item_drop_target(&item)),
            None => Zone::Center,
        },
        move |entering, _| {
            let Some(shared_hover) = shared_hover.upgrade() else {
                return;
            };
            if !entering {
                shared_hover.set_selection_drop_hover(false);
                dnd::preview_active_badge(None);
                return;
            }
            let Some(item) = of_hover.upgrade().and_then(|li| current(&li))
            else {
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
    let (of, targets, anchor_weak) = (
        list_item.downgrade(),
        Rc::downgrade(shared),
        cell.downgrade(),
    );
    context_menu(&cell, &shared.shell, move |panel, tx| {
        if dnd::is_drag_blocked() {
            return None;
        }
        let (of, targets) = (of.upgrade()?, targets.upgrade()?);
        let item = current(&of)?;
        let ids = targets.drag_targets(item.id);
        let def_kind = (ids.len() == 1)
            .then(|| effective_def_kind(&item))
            .flatten();
        let menu = match def_kind {
            Some(DefItemKind::Tag) => {
                if let Some(tag) = parse_tag_title(&definition_key(&item)) {
                    build_tag_menu(panel, tx, tag, Origin::Library, false)
                } else {
                    gtk::Box::new(gtk::Orientation::Vertical, 4)
                }
            }
            Some(DefItemKind::Type) => {
                let tag_type = TagType::from(definition_key(&item));
                build_type_menu(panel, tx, tag_type)
            }
            None => gtk::Box::new(gtk::Orientation::Vertical, 4),
        };
        if ids.len() == 1 {
            if let Some(target) = registerable_volatile_def(&item) {
                let btn =
                    panel.button("登録", tx, Msg::RegisterVolatileDef(target));
                menu.prepend(&btn);
            }
        }
        append_icon_actions(&menu, &item, &anchor_weak, panel, &targets);
        Some(menu)
    });
    if matches!(track, TrackKind::MediaCell | TrackKind::NameCell) {
        let motion = gtk::EventControllerMotion::new();
        let (of_enter, sh_enter) =
            (list_item.downgrade(), Rc::downgrade(shared));
        motion.connect_enter(move |_, _, _| {
            let (Some(li), Some(sh)) = (of_enter.upgrade(), sh_enter.upgrade())
            else {
                return;
            };
            sh.set_list_cell_hover(track, current(&li).map(|i| i.id));
        });
        let (of_leave, sh_leave) =
            (list_item.downgrade(), Rc::downgrade(shared));
        motion.connect_leave(move |_| {
            let (Some(li), Some(sh)) = (of_leave.upgrade(), sh_leave.upgrade())
            else {
                return;
            };
            if let Some(item) = current(&li) {
                sh.clear_list_cell_hover_if(track, item.id);
            } else {
                sh.set_list_cell_hover(track, None);
            }
        });
        content.add_controller(motion);
    }
    if !handle {
        return;
    }
    content.add_css_class(HANDLE);
    let (of, source) = (list_item.downgrade(), Rc::downgrade(shared));
    dnd::drag_source(&content, move |drag| {
        let (of, source) = (of.upgrade()?, source.upgrade()?);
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

pub(in crate::browser) fn factory(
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
            setup_cell(list_item, &setup_shared, class, handle, track);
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
            if matches!(track, TrackKind::MediaCell | TrackKind::NameCell) {
                let hovered = bind_shared.active_list_hover() == Some(item.id);
                set_class(&content, "item-row-hover", hovered);
            }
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
        if matches!(track, TrackKind::MediaCell | TrackKind::NameCell) {
            if let Some(content) =
                list_item.child().and_then(|c| c.first_child())
            {
                content.remove_css_class("item-row-hover");
            }
            if let Some(item) = current(list_item) {
                unbind_shared.clear_list_cell_hover_if(track, item.id);
            }
        }
        unbind_shared.untrack_bound(track, list_item);
        let pos = list_item.position();
        let should_unbind = match track {
            TrackKind::Card => !unbind_shared.list_view.get(),
            TrackKind::MediaCell => unbind_shared.list_view.get(),
            TrackKind::NameCell | TrackKind::ColumnCell => false,
        };
        if should_unbind {
            unbind_shared.thumbs.unbind_thumb(pos);
        }
    });
    factory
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

pub(in crate::browser) fn refresh_bound_cards(shared: &Shared) {
    let size = shared.grid_size.get();
    rebind_list_items(&shared.bound_cards, shared, |card, item, pos, _, _| {
        fill_card(shared, card, item, pos);
        let cell = card.parent();
        sync_item_card_id_tab(cell.as_ref(), item, size);
    });
}

pub(in crate::browser) fn refresh_bound_media_cells(shared: &Shared) {
    rebind_list_items(
        &shared.bound_media_cells,
        shared,
        |row, item, pos, trash, checked| {
            fill_media(shared, row, item, pos, trash, checked);
        },
    );
}

fn find_thumb_frame(container: &gtk::Box) -> Option<gtk::Box> {
    let mut child = container.first_child();
    while let Some(w) = child {
        if w.has_css_class("thumb-frame") {
            return w.downcast::<gtk::Box>().ok();
        }
        child = w.next_sibling();
    }
    None
}

pub(in crate::browser) fn refresh_bound_text_thumbs(shared: &Shared) {
    let list_view = shared.list_view.get();
    let size = if list_view {
        shared.list_size.get().clamp_for_list()
    } else {
        shared.grid_size.get()
    };
    if !size.is_thumbnail() {
        return;
    }
    let (pane_w, pane_h) = shared.pane_size.get();
    let (tw, th) = if list_view {
        compute_list_thumb_size(size, pane_w, pane_h)
    } else {
        let layout = compute_grid_layout(size, pane_w, pane_h);
        (layout.thumb_width, layout.thumb_height)
    };
    let slot = if list_view {
        &shared.bound_media_cells
    } else {
        &shared.bound_cards
    };
    let items: Vec<gtk::ListItem> = {
        let mut refs = slot.borrow_mut();
        refs.retain(|w| w.upgrade().is_some());
        refs.iter().filter_map(|w| w.upgrade()).collect()
    };
    let modes = shared.thumb_display_modes.borrow();
    for list_item in items {
        let Some(item) = current(&list_item) else {
            continue;
        };
        if !matches!(thumb_source_for(&item), ThumbSource::TextFile { .. }) {
            continue;
        }
        if thumb_display_mode_for(&modes, &item) == ThumbDisplayMode::Icon {
            continue;
        }
        let Some(content) = list_item
            .child()
            .and_then(|c| c.first_child())
            .and_downcast::<gtk::Box>()
        else {
            continue;
        };
        let Some(thumb_box) = find_thumb_frame(&content) else {
            continue;
        };
        shared.thumbs.bind_thumb(
            list_item.position(),
            &item,
            &thumb_box,
            tw,
            th,
            thumb_box.scale_factor(),
        );
    }
}
