use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::{Item, ItemKind, TagType};

use super::super::dnd::{self, Zone};
use super::super::identicon::item_id_badge_content;
use super::super::preview::{
    build_close_button, build_mode_switcher, build_nav_pos_label,
    build_preview_body, build_text_editor_preview, BuiltPreview,
    PreparedImageViewer, TextEditInit,
};
use super::super::{
    ancestor, button, clear, scrolled, set_class, stack_icon_widget, Tx,
};
use super::Items;
use crate::app::Msg;
use crate::model::drafts::DraftStore;
use crate::model::open_apps::{
    discover_open_apps, open_app_key_for, resolve_gicon_image,
    resolve_open_app, split_button_icon, split_button_label, OpenAppPref,
    ResolvedOpenApp,
};
use crate::model::preview::{
    clamp_text_font_size, focus_wheel_step, item_editability, load_preview,
    side_nav_height, Editability, FocusNav, FocusPreviewMode, PreviewContent,
    PreviewKind,
};
use crate::model::tags::{
    definition_key, focus_actions_for, focus_type_for_definition,
    format_item_id_copy_text, format_item_id_tooltip, icon_name, item_path,
    item_title, meta_wildcard_hint, parse_tag_title, type_property_badges,
    FocusAction,
};
use crate::model::ui_prefs::{focus_preview_enabled_in, focus_preview_mode_in};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::items) struct InlineEditRequest {
    pub item_id: ItemId,
    pub base_text: String,
    pub restored_draft: Option<String>,
    pub draft_store: DraftStore,
    pub generation: u64,
}

pub(super) type FocusRenderState = (
    Vec<Item>,
    Option<bool>,
    Vec<String>,
    bool,
    BTreeMap<String, FocusPreviewMode>,
    BTreeMap<String, bool>,
    Option<FocusNav>,
    Option<(ItemId, u64)>,
);

struct PreviewFocusSpec<'a> {
    focused: &'a [Item],
    title: String,
    kind: PreviewKind,
    mode: FocusPreviewMode,
    nav: Option<FocusNav>,
    built: BuiltPreview,
    stage_pin: Option<bool>,
    preview: bool,
    has_tab: bool,
    edit_state: Option<gtk::Widget>,
    editing: bool,
}

struct IconFocusSpec<'a> {
    focused: &'a [Item],
    first: &'a Item,
    title: String,
    prop_badges: &'a [String],
    nav: Option<FocusNav>,
    stage_pin: Option<bool>,
    preview: bool,
    edit_state: Option<gtk::Widget>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardLayout {
    Compact,
    FixedMedium,
    Large,
    Viewer,
}

pub(in crate::ui::items) fn focus_top_bar_left_margin(
    tab_w: i32,
    card_pad_left: i32,
) -> i32 {
    if tab_w <= 0 {
        return 0;
    }
    (tab_w + 6 - (2 + card_pad_left)).max(0)
}

fn is_on_focus_backdrop(gesture: &gtk::GestureClick, x: f64, y: f64) -> bool {
    let picked = gesture
        .widget()
        .and_then(|dimmer| dimmer.pick(x, y, gtk::PickFlags::DEFAULT));
    let on_fg = |w: &gtk::Widget| {
        w.has_css_class("focus-card")
            || w.has_css_class("focus-id-tab")
            || w.has_css_class("focus-nav-side")
    };
    picked.is_some_and(|picked| ancestor(&picked, on_fg).is_none())
}

fn side_nav_button(
    label: &str,
    name: &str,
    tip: &str,
    msg: Msg,
    align: gtk::Align,
    tx: &Tx,
) -> gtk::Button {
    let btn = button(label, tx, msg);
    btn.set_widget_name(name);
    btn.add_css_class("focus-nav-side");
    btn.set_tooltip_text(Some(tip));
    btn.set_halign(align);
    btn.set_valign(gtk::Align::Fill);
    btn.set_margin_top(0);
    btn.set_margin_bottom(0);
    btn.set_margin_start(0);
    btn.set_margin_end(0);
    btn.set_visible(false);
    btn
}

pub(super) fn focus_layer(
    overlay: &gtk::Overlay,
    tx: &Tx,
    focus_nav: &Rc<Cell<Option<FocusNav>>>,
) -> (
    gtk::Overlay,
    gtk::Overlay,
    gtk::Box,
    gtk::Box,
    Rc<RefCell<Option<String>>>,
    gtk::Button,
    gtk::Button,
) {
    let dimmer = gtk::Overlay::new();
    dimmer.add_css_class("focus-dimmer");
    dimmer.set_visible(false);
    let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    host.set_hexpand(true);
    host.set_vexpand(true);
    let shell = gtk::Overlay::new();
    shell.set_widget_name("focus-card-shell");
    shell.add_css_class("focus-card-shell");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("focus-card");
    card.set_halign(gtk::Align::Fill);
    card.set_valign(gtk::Align::Fill);
    card.set_vexpand(true);
    card.set_size_request(400, -1);
    let card_scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    card_scroll.connect_scroll(|_, _, _| glib::Propagation::Stop);
    card.add_controller(card_scroll);
    shell.set_child(Some(&card));

    let id_tab = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    id_tab.set_widget_name("focus-id-tab");
    id_tab.add_css_class("focus-id-tab");
    id_tab.set_halign(gtk::Align::Start);
    id_tab.set_valign(gtk::Align::Start);
    id_tab.set_visible(false);
    let tab_scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    tab_scroll.connect_scroll(|_, _, _| glib::Propagation::Stop);
    id_tab.add_controller(tab_scroll);
    let id_copy: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let tab_click = gtk::GestureClick::new();
    tab_click.set_button(gdk::BUTTON_PRIMARY);
    tab_click.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
    });
    let (copy_ref, tx_copy) = (id_copy.clone(), tx.clone());
    tab_click.connect_released(move |_, _, _, _| {
        if let Some(text) = copy_ref.borrow().clone() {
            tx_copy.emit(Msg::CopyText(text));
        }
    });
    id_tab.add_controller(tab_click);
    shell.add_overlay(&id_tab);

    host.append(&shell);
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
    let prev_w: gtk::Widget = nav_prev.clone().upcast();
    let next_w: gtk::Widget = nav_next.clone().upcast();
    dimmer.connect_get_child_position(move |ov, widget| {
        let is_next = if widget == &prev_w {
            false
        } else if widget == &next_w {
            true
        } else {
            return None;
        };
        let (ov_w, ov_h) = (ov.width(), ov.height());
        if ov_w <= 0 || ov_h <= 0 {
            return None;
        }
        let (min_w, nat_w, _, _) =
            widget.measure(gtk::Orientation::Horizontal, -1);
        let w = nat_w.max(min_w).min(ov_w);
        let (min_h, _, _, _) = widget.measure(gtk::Orientation::Vertical, w);
        let h = side_nav_height(ov_h).max(min_h).min(ov_h);
        let x = if is_next { (ov_w - w).max(0) } else { 0 };
        let y = ((ov_h - h) / 2).max(0);
        Some(gdk::Rectangle::new(x, y, w, h))
    });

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
    (dimmer, shell, card, id_tab, id_copy, nav_prev, nav_next)
}

fn member_focus_msg(item: &Item) -> Option<Msg> {
    if item.item_kind == ItemKind::Tag {
        return parse_tag_title(&definition_key(item)).map(Msg::FocusTag);
    }
    if item.item_kind == ItemKind::Type {
        return Some(Msg::FocusType(TagType::from(definition_key(item))));
    }
    item.id.is_stored().then(|| Msg::FocusItems(vec![item.id]))
}

#[derive(Clone, Copy)]
enum HotkeyCap {
    Text(&'static str),
    Return,
}

fn action_button_parts(
    icon_name: &str,
    label: &str,
    tx: &Tx,
    msg: Msg,
) -> (gtk::Button, gtk::Image, gtk::Label) {
    let btn = gtk::Button::new();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_halign(gtk::Align::Center);
    row.set_valign(gtk::Align::Center);
    let icon = gtk::Image::from_icon_name(icon_name);
    icon.set_pixel_size(15);
    let text = gtk::Label::new(Some(label));
    row.append(&icon);
    row.append(&text);
    btn.set_child(Some(&row));
    let tx = tx.clone();
    btn.connect_clicked(move |_| tx.emit(msg.clone()));
    (btn, icon, text)
}

fn action_button_with_icon(
    icon_name: &str,
    label: &str,
    tx: &Tx,
    msg: Msg,
) -> gtk::Button {
    action_button_parts(icon_name, label, tx, msg).0
}

fn return_key_glyph() -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(14);
    area.set_content_height(11);
    area.set_halign(gtk::Align::Center);
    area.set_draw_func(|widget, cr, w, h| {
        let fg = widget.color();
        cr.set_source_rgba(
            fg.red() as f64,
            fg.green() as f64,
            fg.blue() as f64,
            fg.alpha() as f64,
        );
        cr.set_line_width(1.3);
        let (wf, hf) = (w as f64, h as f64);
        let right = wf - 2.0;
        let top = 2.0;
        let mid_y = hf * 0.62;
        let left = 2.0;
        cr.move_to(right, top);
        cr.line_to(right, mid_y);
        cr.line_to(left, mid_y);
        // DrawingArea draw_func returns (); rendering errors cannot propagate.
        let _ = cr.stroke();
        cr.move_to(left + 2.8, mid_y - 2.6);
        cr.line_to(left, mid_y);
        cr.line_to(left + 2.8, mid_y + 2.6);
        // DrawingArea draw_func returns (); rendering errors cannot propagate.
        let _ = cr.stroke();
    });
    area
}

fn with_hotkey_slot(widget: gtk::Widget, keys: &[HotkeyCap]) -> gtk::Box {
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 3);
    slot.add_css_class("focus-action-slot");
    slot.set_valign(gtk::Align::Start);
    slot.append(&widget);
    if keys.is_empty() {
        return slot;
    }
    let hk = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    hk.add_css_class("focus-action-hotkey");
    hk.set_halign(gtk::Align::Center);
    for (idx, cap) in keys.iter().enumerate() {
        if idx > 0 {
            let plus = gtk::Label::new(Some("+"));
            plus.add_css_class("focus-kbd-plus");
            hk.append(&plus);
        }
        let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        chip.add_css_class("focus-kbd");
        chip.set_valign(gtk::Align::Center);
        match cap {
            HotkeyCap::Text(txt) => {
                let lbl = gtk::Label::new(Some(txt));
                chip.append(&lbl);
            }
            HotkeyCap::Return => {
                chip.add_css_class("focus-kbd-return");
                chip.set_halign(gtk::Align::Center);
                let glyph = return_key_glyph();
                glyph.set_hexpand(true);
                chip.append(&glyph);
            }
        }
        hk.append(&chip);
    }
    slot.append(&hk);
    slot
}

/// Return indices of actions to move into the overflow menu, lowest priority
/// first (and rightmost first on ties), until the remaining bar fits.
pub(in crate::ui::items) fn select_overflow_indices(
    available_width: i32,
    fixed_width: i32,
    spacing: i32,
    items: &[(usize, i32, u8)],
) -> Vec<usize> {
    let mut kept: Vec<(usize, i32, u8)> = items.to_vec();
    let mut dropped = Vec::new();
    loop {
        let kept_w: i32 = kept.iter().map(|(_, w, _)| *w).sum();
        let total = fixed_width + kept_w + spacing * (kept.len() as i32);
        if total <= available_width || kept.is_empty() {
            break;
        }
        let Some((pos, &(idx, _, _))) = kept
            .iter()
            .enumerate()
            .min_by_key(|(_, (i, _, prio))| (*prio, std::cmp::Reverse(*i)))
        else {
            break;
        };
        kept.remove(pos);
        dropped.push(idx);
    }
    dropped
}

struct ActionEntry {
    slot: gtk::Box,
    icon: &'static str,
    label: &'static str,
    msg: Msg,
    priority: u8,
}

fn build_more_menu_item(
    icon_name: &str,
    label: &str,
    hotkey_hint: Option<&str>,
    name: Option<&str>,
    panel: &super::super::overlay::Panel,
    tx: &Tx,
    msg: Msg,
) -> gtk::Button {
    let btn = gtk::Button::new();
    if let Some(name) = name {
        btn.set_widget_name(name);
    }
    btn.add_css_class("flat");
    btn.add_css_class("focus-more-menu-item");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let icon = gtk::Image::from_icon_name(icon_name);
    icon.set_pixel_size(15);
    let text = gtk::Label::new(Some(label));
    text.set_halign(gtk::Align::Start);
    text.set_xalign(0.0);
    text.set_hexpand(true);
    row.append(&icon);
    row.append(&text);
    if let Some(hint) = hotkey_hint {
        let hk = gtk::Label::new(Some(hint));
        hk.add_css_class("dim-label");
        hk.add_css_class("focus-kbd-plus");
        hk.set_margin_start(12);
        row.append(&hk);
    }
    btn.set_child(Some(&row));
    let (panel, tx) = (panel.clone(), tx.clone());
    btn.connect_clicked(move |_| {
        panel.close();
        tx.emit(msg.clone());
    });
    btn
}

fn build_focus_title_widget(
    focused: &[Item],
    title: String,
    title_class: &str,
    ellipsize: gtk::pango::EllipsizeMode,
    hexpand: bool,
    preview: bool,
    tx: &Tx,
) -> gtk::Widget {
    let editable = focused.len() == 1 && focused[0].id.is_stored() && !preview;
    let slot = gtk::Stack::new();
    slot.set_widget_name("focus-title-slot");
    slot.set_transition_type(gtk::StackTransitionType::None);
    slot.set_hhomogeneous(true);
    slot.set_vhomogeneous(true);
    slot.set_hexpand(true);
    slot.set_halign(gtk::Align::Fill);
    slot.set_valign(gtk::Align::Center);

    let label = gtk::Label::new(Some(&title));
    label.set_widget_name("focus-title-label");
    label.add_css_class(title_class);
    label.set_hexpand(hexpand);
    label.set_halign(if hexpand {
        gtk::Align::Start
    } else {
        gtk::Align::Center
    });
    label.set_ellipsize(ellipsize);
    let paths: Vec<_> = focused.iter().filter_map(item_path).collect();
    let drag_title = title.clone();
    dnd::drag_source(&label, move |_| {
        (!paths.is_empty()).then(|| (drag_title.clone(), dnd::files(&paths)))
    });
    slot.add_named(&label, Some("label"));
    slot.set_visible_child_name("label");

    if !editable {
        return slot.upcast();
    }
    label.add_css_class("focus-title-editable");
    label.set_tooltip_text(Some("クリックして名前を変更"));

    let entry = gtk::Entry::new();
    entry.set_widget_name("focus-title-entry");
    entry.add_css_class("focus-title-entry");
    entry.add_css_class(title_class);
    entry.set_width_chars(1);
    entry.set_hexpand(true);
    entry.set_halign(gtk::Align::Fill);
    if !hexpand {
        gtk::prelude::EditableExt::set_alignment(&entry, 0.5);
    }
    slot.add_named(&entry, Some("entry"));

    let editing = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let (slot_enter, entry_enter, editing_enter, title_enter) =
        (slot.clone(), entry.clone(), editing.clone(), title.clone());
    click.connect_released(move |_, _, _, _| {
        if editing_enter.replace(true) {
            return;
        }
        entry_enter.set_text(&title_enter);
        slot_enter.set_visible_child_name("entry");
        entry_enter.grab_focus();
        entry_enter.select_region(0, -1);
    });
    label.add_controller(click);

    let (slot_ok, editing_ok, tx_ok) =
        (slot.clone(), editing.clone(), tx.clone());
    entry.connect_activate(move |e| {
        if !editing_ok.replace(false) {
            return;
        }
        let next = e.text().to_string();
        slot_ok.set_visible_child_name("label");
        tx_ok.emit(Msg::RenameFocusedItem(next));
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (slot_esc, editing_esc) = (slot.clone(), editing.clone());
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape && editing_esc.replace(false) {
            slot_esc.set_visible_child_name("label");
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    entry.add_controller(keys);

    let focus = gtk::EventControllerFocus::new();
    let (slot_blur, entry_blur, editing_blur, tx_blur, title_blur) =
        (slot.clone(), entry.clone(), editing, tx.clone(), title);
    focus.connect_leave(move |_| {
        let (slot_idle, entry_idle, editing_idle, tx_idle, title_idle) = (
            slot_blur.clone(),
            entry_blur.clone(),
            editing_blur.clone(),
            tx_blur.clone(),
            title_blur.clone(),
        );
        glib::idle_add_local_once(move || {
            if !editing_idle.replace(false) {
                return;
            }
            let next = entry_idle.text().to_string();
            slot_idle.set_visible_child_name("label");
            if next.trim() != title_idle {
                tx_idle.emit(Msg::RenameFocusedItem(next));
            }
        });
    });
    entry.add_controller(focus);

    slot.upcast()
}

#[derive(Clone)]
struct OpenAppsMenuCtx {
    item: Item,
    can_inline_edit: bool,
    tx: Tx,
    panel: super::super::overlay::Panel,
    overrides: Rc<RefCell<BTreeMap<String, OpenAppPref>>>,
    split_sync: Rc<RefCell<Option<super::OpenOverridesSync>>>,
    menu_sync: Rc<RefCell<Option<super::OpenOverridesSync>>>,
}

struct OpenAppMenuRow {
    resolved: ResolvedOpenApp,
    row: gtk::Box,
    radio: Option<gtk::Button>,
}

fn apply_open_apps_menu_state(
    rows: &[OpenAppMenuRow],
    effective: &ResolvedOpenApp,
) {
    for row in rows {
        let is_default = *effective == row.resolved;
        set_class(&row.row, "focus-open-app-row-default", is_default);
        if let Some(radio) = &row.radio {
            let radio_icon = if is_default {
                "radio-checked-symbolic"
            } else {
                "radio-symbolic"
            };
            radio.set_icon_name(radio_icon);
            set_class(radio, "focus-radio-active", is_default);
            set_class(radio, "focus-edit-icon-idle", !is_default);
            let tip = if is_default {
                "現在の既定"
            } else {
                "この種別の既定として設定"
            };
            radio.set_tooltip_text(Some(tip));
        }
    }
}

fn build_open_apps_menu(
    ctx: &OpenAppsMenuCtx,
    overrides: &BTreeMap<String, OpenAppPref>,
) -> (gtk::Box, Vec<OpenAppMenuRow>) {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.set_widget_name("focus-open-apps-menu");
    list.set_margin_top(4);
    list.set_margin_bottom(4);
    list.set_margin_start(4);
    list.set_margin_end(4);
    let key = open_app_key_for(&ctx.item);
    let effective = resolve_open_app(overrides, &ctx.item, ctx.can_inline_edit);
    let candidates = discover_open_apps(&ctx.item, ctx.can_inline_edit);
    if candidates.is_empty() {
        let empty = gtk::Label::new(Some("利用可能なアプリが見つかりません"));
        empty.add_css_class("dim-label");
        list.append(&empty);
        return (list, Vec::new());
    }
    let radio_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    if key.is_some() {
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        header.add_css_class("focus-open-apps-header");
        let open_hdr = gtk::Label::new(Some("開く"));
        open_hdr.set_halign(gtk::Align::Start);
        open_hdr.set_xalign(0.0);
        open_hdr.set_hexpand(true);
        open_hdr.set_margin_start(8);
        let sep = gtk::Separator::new(gtk::Orientation::Vertical);
        sep.add_css_class("focus-open-apps-sep");
        let def_hdr = gtk::Label::new(Some("既定"));
        def_hdr.set_halign(gtk::Align::Center);
        radio_group.add_widget(&def_hdr);
        header.append(&open_hdr);
        header.append(&sep);
        header.append(&def_hdr);
        list.append(&header);

        let hsep = gtk::Separator::new(gtk::Orientation::Horizontal);
        hsep.add_css_class("focus-open-apps-sep");
        hsep.set_margin_top(2);
        hsep.set_margin_bottom(2);
        list.append(&hsep);
    }
    let mut rows = Vec::with_capacity(candidates.len());
    for cand in candidates {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.add_css_class("focus-open-app-row");

        let open = gtk::Button::new();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let icon =
            resolve_gicon_image(cand.gicon.as_ref(), cand.fallback_icon, 16);
        let lbl = gtk::Label::new(Some(&cand.label));
        lbl.set_halign(gtk::Align::Start);
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        content.append(&icon);
        content.append(&lbl);
        open.set_child(Some(&content));
        if cand.resolved == ResolvedOpenApp::BuiltinEditor {
            open.set_widget_name("open-app-launch-selector");
        }
        open.add_css_class("flat");
        open.add_css_class("focus-open-app-btn");
        open.set_hexpand(true);
        if let Some(detail) = &cand.detail {
            open.set_tooltip_text(Some(detail));
        }
        let target_resolved = cand.resolved.clone();
        let (tx_open, panel_open) = (ctx.tx.clone(), ctx.panel.clone());
        open.connect_clicked(move |_| {
            panel_open.close();
            tx_open.emit(Msg::OpenFocusedWith(target_resolved.clone()));
        });
        row.append(&open);

        let radio = key.as_ref().map(|key_name| {
            let vsep = gtk::Separator::new(gtk::Orientation::Vertical);
            vsep.add_css_class("focus-open-apps-sep");
            row.append(&vsep);

            let radio = gtk::Button::from_icon_name("radio-symbolic");
            if cand.resolved == ResolvedOpenApp::BuiltinEditor {
                radio.set_widget_name("open-app-radio-selector");
            }
            radio.add_css_class("flat");
            radio.add_css_class("focus-open-radio-btn");
            radio.set_halign(gtk::Align::Center);
            radio.set_valign(gtk::Align::Center);
            radio_group.add_widget(&radio);
            let (tx_pin, overrides_ref) =
                (ctx.tx.clone(), ctx.overrides.clone());
            let (split_slot, menu_slot) =
                (ctx.split_sync.clone(), ctx.menu_sync.clone());
            let (k, next_pref) = (key_name.clone(), cand.pref.clone());
            radio.connect_clicked(move |_| {
                let mut next_map = overrides_ref.borrow().clone();
                match &next_pref {
                    Some(pref) => {
                        next_map.insert(k.clone(), pref.clone());
                    }
                    None => {
                        next_map.remove(&k);
                    }
                }
                *overrides_ref.borrow_mut() = next_map.clone();
                if let Some(sync) = split_slot.borrow().clone() {
                    sync(&next_map);
                }
                if let Some(sync) = menu_slot.borrow().clone() {
                    sync(&next_map);
                }
                tx_pin.emit(Msg::SetOpenAppOverride {
                    key: k.clone(),
                    pref: next_pref.clone(),
                });
            });
            row.append(&radio);
            radio
        });
        list.append(&row);
        rows.push(OpenAppMenuRow {
            resolved: cand.resolved,
            row,
            radio,
        });
    }
    apply_open_apps_menu_state(&rows, &effective);
    (list, rows)
}

fn build_edit_state_widget(
    focused: &[Item],
    editing: bool,
    preview: bool,
    tx: &Tx,
) -> (Option<gtk::Widget>, Option<gtk::Box>) {
    if preview {
        return (None, None);
    }
    let [only] = focused else {
        return (None, None);
    };
    if editing {
        let box_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        box_row.set_valign(gtk::Align::Center);
        let icon = gtk::Image::from_icon_name("document-edit-symbolic");
        icon.add_css_class("focus-edit-icon-active");
        icon.set_tooltip_text(Some("編集中"));
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.set_widget_name("focus-edit-dirty-dot");
        dot.add_css_class("focus-edit-dirty-dot");
        dot.set_valign(gtk::Align::Center);
        dot.set_tooltip_text(Some("未保存の変更があります"));
        dot.set_visible(false);
        box_row.append(&icon);
        box_row.append(&dot);
        return (Some(box_row.upcast()), Some(dot));
    }
    match item_editability(only) {
        Editability::Editable => {
            let btn = gtk::Button::from_icon_name("document-edit-symbolic");
            btn.set_widget_name("focus-edit-state-btn");
            btn.add_css_class("flat");
            btn.add_css_class("focus-edit-state-btn");
            btn.add_css_class("focus-edit-icon-idle");
            btn.set_valign(gtk::Align::Center);
            btn.set_tooltip_text(Some("クリックで編集"));
            let tx = tx.clone();
            btn.connect_clicked(move |_| tx.emit(Msg::StartInlineEdit));
            (Some(btn.upcast()), None)
        }
        Editability::ReadOnly(reason) => {
            let icon =
                gtk::Image::from_icon_name("system-lock-screen-symbolic");
            icon.add_css_class("focus-edit-icon-locked");
            icon.set_valign(gtk::Align::Center);
            icon.set_tooltip_text(Some(&reason));
            (Some(icon.upcast()), None)
        }
        Editability::NotApplicable => (None, None),
    }
}

impl Items {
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

    pub fn set_open_app_overrides(
        &self,
        overrides: &BTreeMap<String, OpenAppPref>,
    ) {
        if *self.open_app_overrides.borrow() == *overrides {
            return;
        }
        *self.open_app_overrides.borrow_mut() = overrides.clone();
        if let Some(sync) = self.open_split_sync.borrow().clone() {
            sync(overrides);
        }
        if let Some(sync) = self.open_menu_sync.borrow().clone() {
            sync(overrides);
        }
    }

    pub fn begin_inline_edit(
        &self,
        item_id: ItemId,
        base_text: String,
        restored_draft: Option<String>,
        draft_store: DraftStore,
    ) {
        self.clear_active_editor_timer();
        let next_gen = self.edit_generation.get().wrapping_add(1);
        self.edit_generation.set(next_gen);
        *self.edit_request.borrow_mut() = Some(InlineEditRequest {
            item_id,
            base_text,
            restored_draft,
            draft_store,
            generation: next_gen,
        });
    }

    pub fn end_inline_edit(&self) {
        self.clear_active_editor_timer();
        self.edit_request.borrow_mut().take();
        self.active_editor.borrow_mut().take();
    }

    pub fn active_editor_text(&self) -> Option<(ItemId, u64, String)> {
        let guard = self.active_editor.borrow();
        let editor = guard.as_ref()?;
        Some((editor.item_id, editor.base_hash, editor.current_text()))
    }

    pub fn flush_active_draft(&self) -> Result<bool, String> {
        let editor = self.active_editor.borrow().clone();
        let Some(editor) = editor else {
            return Ok(false);
        };
        editor.flush_draft()
    }

    pub fn draft_flusher(&self) -> impl Fn() + 'static {
        let active = self.active_editor.clone();
        move || {
            let editor = active.borrow().clone();
            if let Some(editor) = editor {
                // Window shutdown cannot surface a UI toast; flush best-effort.
                let _ = editor.flush_draft();
            }
        }
    }

    fn clear_active_editor_timer(&self) {
        if let Some(editor) = self.active_editor.borrow().as_ref() {
            editor.cancel_timer();
        }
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
            &self.focus_shell,
            "focus-card-shell-large",
            layout == CardLayout::Large,
        );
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
                self.focus_shell.set_halign(gtk::Align::Center);
                self.focus_shell.set_valign(gtk::Align::Center);
                self.focus_shell.set_hexpand(false);
                self.focus_shell.set_vexpand(true);
                self.card.set_halign(gtk::Align::Center);
                self.card.set_valign(gtk::Align::Center);
                self.card.set_hexpand(false);
                self.card.set_vexpand(true);
                self.card.set_size_request(400, -1);
            }
            CardLayout::FixedMedium => {
                self.focus_shell.set_halign(gtk::Align::Center);
                self.focus_shell.set_valign(gtk::Align::Center);
                self.focus_shell.set_hexpand(false);
                self.focus_shell.set_vexpand(true);
                self.card.set_halign(gtk::Align::Center);
                self.card.set_valign(gtk::Align::Center);
                self.card.set_hexpand(false);
                self.card.set_vexpand(true);
                self.card.set_size_request(560, 440);
            }
            CardLayout::Large | CardLayout::Viewer => {
                self.focus_shell.set_halign(gtk::Align::Fill);
                self.focus_shell.set_valign(gtk::Align::Fill);
                self.focus_shell.set_hexpand(true);
                self.focus_shell.set_vexpand(true);
                self.card.set_halign(gtk::Align::Fill);
                self.card.set_valign(gtk::Align::Fill);
                self.card.set_hexpand(true);
                self.card.set_vexpand(true);
                self.card.set_size_request(-1, -1);
            }
        }
    }

    fn build_viewer_id_badge(&self, focused: &[Item]) -> Option<gtk::Box> {
        let first = focused.first()?;
        let target = focused.iter().find(|i| i.id.is_stored()).unwrap_or(first);
        let stacked = focused.len() > 1;
        let content = item_id_badge_content(target, stacked, 15);
        let copy_text = format_item_id_copy_text(focused);
        let has_copy = copy_text.is_some();
        let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        badge.set_widget_name("focus-viewer-id");
        badge.add_css_class("focus-viewer-id");
        set_class(&badge, "focus-viewer-id-volatile", !has_copy);
        badge.set_valign(gtk::Align::Center);
        badge.set_tooltip_text(format_item_id_tooltip(focused).as_deref());
        badge.append(&content);
        if let Some(copy_text) = copy_text {
            let tx = self.shared.ctx.tx.clone();
            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_PRIMARY);
            click.connect_pressed(|gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
            });
            click.connect_released(move |_, _, _, _| {
                tx.emit(Msg::CopyText(copy_text.clone()));
            });
            badge.add_controller(click);
        }
        Some(badge)
    }

    fn sync_focus_id_tab(&self, focused: &[Item], show: bool) -> bool {
        clear(&self.focus_id_tab);
        *self.focus_id_copy.borrow_mut() = None;
        let Some(first) = focused.first().filter(|_| show) else {
            self.focus_id_tab.set_tooltip_text(None);
            set_class(&self.focus_id_tab, "focus-id-tab-volatile", false);
            self.focus_id_tab.set_visible(false);
            return false;
        };
        let target = focused.iter().find(|i| i.id.is_stored()).unwrap_or(first);
        let stacked = focused.len() > 1;
        let content = item_id_badge_content(target, stacked, 15);
        let copy_text = format_item_id_copy_text(focused);
        let has_copy = copy_text.is_some();
        self.focus_id_tab.append(&content);
        self.focus_id_tab
            .set_tooltip_text(format_item_id_tooltip(focused).as_deref());
        set_class(&self.focus_id_tab, "focus-id-tab-volatile", !has_copy);
        *self.focus_id_copy.borrow_mut() = copy_text;
        self.focus_id_tab.set_visible(true);
        true
    }

    fn build_open_split_button(&self, focused: &[Item]) -> gtk::Widget {
        let tx = &self.shared.ctx.tx;
        let [only] = focused else {
            let b = action_button_with_icon(
                "document-open-symbolic",
                "開く",
                tx,
                Msg::OpenFocused,
            );
            b.set_widget_name("focus-open-btn");
            b.set_tooltip_text(Some("開く (Enter)"));
            return b.upcast();
        };
        let can_inline_edit = item_editability(only) == Editability::Editable;
        let overrides = self.open_app_overrides.borrow().clone();
        let resolved = resolve_open_app(&overrides, only, can_inline_edit);
        let split = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        split.add_css_class("linked");
        split.add_css_class("focus-open-split");

        let label = split_button_label(&resolved);
        let (main, main_icon, main_label) = action_button_parts(
            split_button_icon(&resolved),
            label,
            tx,
            Msg::OpenFocused,
        );
        main.set_widget_name("focus-open-btn");
        main.set_tooltip_text(Some(&format!("{label} (Enter)")));
        let item_sync = only.clone();
        let main_sync = main.clone();
        *self.open_split_sync.borrow_mut() = Some(Rc::new(move |next_map| {
            let next = resolve_open_app(next_map, &item_sync, can_inline_edit);
            let next_label = split_button_label(&next);
            main_icon.set_icon_name(Some(split_button_icon(&next)));
            main_label.set_label(next_label);
            main_sync.set_tooltip_text(Some(&format!("{next_label} (Enter)")));
        }));
        split.append(&main);

        let menu_btn = gtk::Button::with_label("▾");
        menu_btn.set_widget_name("focus-open-menu-btn");
        menu_btn.add_css_class("focus-open-menu-btn");
        menu_btn.set_tooltip_text(Some("別のアプリで開く / 既定を設定"));
        let menu_ctx = OpenAppsMenuCtx {
            item: only.clone(),
            can_inline_edit,
            tx: tx.clone(),
            panel: self.shared.ctx.panel.clone(),
            overrides: self.open_app_overrides.clone(),
            split_sync: self.open_split_sync.clone(),
            menu_sync: self.open_menu_sync.clone(),
        };
        menu_btn.connect_clicked(move |btn| {
            let (list, rows) =
                build_open_apps_menu(&menu_ctx, &menu_ctx.overrides.borrow());
            let list_sync = list.clone();
            let item_sync = menu_ctx.item.clone();
            let can_edit = menu_ctx.can_inline_edit;
            *menu_ctx.menu_sync.borrow_mut() = Some(Rc::new(move |next_map| {
                if list_sync.root().is_none() {
                    return;
                }
                let effective =
                    resolve_open_app(next_map, &item_sync, can_edit);
                apply_open_apps_menu_state(&rows, &effective);
            }));
            menu_ctx
                .panel
                .open(btn, 0.0, f64::from(btn.height()), &list);
        });
        split.append(&menu_btn);
        split.upcast()
    }

    fn build_actions_row(
        &self,
        focused: &[Item],
        stage_pin: Option<bool>,
        preview: bool,
        editing: bool,
        available_width: i32,
    ) -> gtk::Box {
        let tx = &self.shared.ctx.tx;
        let spacing = 10;
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, spacing);
        actions.set_halign(gtk::Align::Center);
        actions.set_valign(gtk::Align::Start);

        let mut candidates = Vec::new();
        let mut has_delete = false;
        let single_focus = focused.len() == 1;
        for action in focus_actions_for(focused) {
            if preview && !matches!(action, FocusAction::OpenExternal) {
                continue;
            }
            match action {
                FocusAction::QueryReplace(q) => {
                    let b = action_button_with_icon(
                        "go-up-symbolic",
                        "選択",
                        tx,
                        Msg::SetQuery(q.clone()),
                    );
                    b.set_tooltip_text(Some("この条件でクエリを上書き"));
                    let keys: &[HotkeyCap] = if single_focus {
                        &[HotkeyCap::Return]
                    } else {
                        &[]
                    };
                    candidates.push(ActionEntry {
                        slot: with_hotkey_slot(b.upcast(), keys),
                        icon: "go-up-symbolic",
                        label: "選択",
                        msg: Msg::SetQuery(q),
                        priority: 4,
                    });
                }
                FocusAction::QueryAppend(q) => {
                    let msg = Msg::AppendQuery("&".into(), q);
                    let b = action_button_with_icon(
                        "list-add-symbolic",
                        "& 追加",
                        tx,
                        msg.clone(),
                    );
                    b.set_tooltip_text(Some("この条件を & でクエリへ追加"));
                    candidates.push(ActionEntry {
                        slot: with_hotkey_slot(b.upcast(), &[]),
                        icon: "list-add-symbolic",
                        label: "& 追加",
                        msg,
                        priority: 2,
                    });
                }
                FocusAction::ShowAsItem(q) => {
                    let msg = Msg::SetQuery(q);
                    let b = action_button_with_icon(
                        "text-x-generic-symbolic",
                        "アイテムとして表示",
                        tx,
                        msg.clone(),
                    );
                    b.set_tooltip_text(Some("定義アイテム自身を一覧へ表示"));
                    candidates.push(ActionEntry {
                        slot: with_hotkey_slot(b.upcast(), &[]),
                        icon: "text-x-generic-symbolic",
                        label: "アイテムとして表示",
                        msg,
                        priority: 1,
                    });
                }
                FocusAction::OpenExternal if editing => {
                    let save = action_button_with_icon(
                        "text-editor-symbolic",
                        "書込",
                        tx,
                        Msg::SaveInlineEdit,
                    );
                    save.set_widget_name("focus-save-btn");
                    save.set_tooltip_text(Some("書込 (Ctrl+S)"));
                    candidates.push(ActionEntry {
                        slot: with_hotkey_slot(
                            save.upcast(),
                            &[HotkeyCap::Text("Ctrl"), HotkeyCap::Text("S")],
                        ),
                        icon: "text-editor-symbolic",
                        label: "書込",
                        msg: Msg::SaveInlineEdit,
                        priority: 4,
                    });
                }
                FocusAction::OpenExternal => {
                    let (icon, label) = match focused {
                        [only] => {
                            let can_edit =
                                item_editability(only) == Editability::Editable;
                            let overrides = self.open_app_overrides.borrow();
                            let resolved =
                                resolve_open_app(&overrides, only, can_edit);
                            (
                                split_button_icon(&resolved),
                                split_button_label(&resolved),
                            )
                        }
                        _ => ("document-open-symbolic", "開く"),
                    };
                    candidates.push(ActionEntry {
                        slot: with_hotkey_slot(
                            self.build_open_split_button(focused),
                            &[HotkeyCap::Return],
                        ),
                        icon,
                        label,
                        msg: Msg::OpenFocused,
                        priority: 4,
                    });
                }
                FocusAction::Delete => {
                    has_delete = true;
                }
            }
        }
        if let Some(pinned) = stage_pin.filter(|_| !preview) {
            let (icon, label, tip) = if pinned {
                ("edit-undo-symbolic", "解除", "一時配置へ戻す (P)")
            } else {
                ("go-down-symbolic", "仮留", "下ペインの仮置きへ固定 (P)")
            };
            let pin = action_button_with_icon(
                icon,
                label,
                tx,
                Msg::ToggleFocusedStagePin,
            );
            pin.set_widget_name("focus-stage-pin");
            pin.set_tooltip_text(Some(tip));
            candidates.push(ActionEntry {
                slot: with_hotkey_slot(pin.upcast(), &[HotkeyCap::Text("P")]),
                icon,
                label,
                msg: Msg::ToggleFocusedStagePin,
                priority: 3,
            });
        }

        let close_btn = action_button_with_icon(
            "window-close-symbolic",
            "閉じる",
            tx,
            Msg::ClickBackground,
        );
        close_btn.set_tooltip_text(Some("閉じる (Esc)"));
        let close_slot =
            with_hotkey_slot(close_btn.upcast(), &[HotkeyCap::Text("Esc")]);
        let (_, close_w, _, _) =
            close_slot.measure(gtk::Orientation::Horizontal, -1);

        let more_btn = gtk::Button::with_label("▾");
        more_btn.set_widget_name("focus-more-actions-btn");
        more_btn.add_css_class("focus-more-menu-btn");
        more_btn.set_tooltip_text(Some("その他の操作"));
        let more_slot = with_hotkey_slot(more_btn.clone().upcast(), &[]);
        let (_, more_w, _, _) =
            more_slot.measure(gtk::Orientation::Horizontal, -1);

        let measured: Vec<(usize, i32, u8)> = candidates
            .iter()
            .enumerate()
            .map(|(idx, entry)| {
                let (_, w, _, _) =
                    entry.slot.measure(gtk::Orientation::Horizontal, -1);
                (idx, w, entry.priority)
            })
            .collect();
        let initial_fixed = if has_delete {
            close_w + spacing + more_w
        } else {
            close_w
        };
        let mut overflowed = select_overflow_indices(
            available_width,
            initial_fixed,
            spacing,
            &measured,
        );
        if !has_delete && !overflowed.is_empty() {
            overflowed = select_overflow_indices(
                available_width,
                close_w + spacing + more_w,
                spacing,
                &measured,
            );
        }

        let mut overflow_items = Vec::new();
        for (idx, entry) in candidates.into_iter().enumerate() {
            if overflowed.contains(&idx) {
                overflow_items.push((entry.icon, entry.label, entry.msg));
            } else {
                actions.append(&entry.slot);
            }
        }
        actions.append(&close_slot);

        if has_delete || !overflow_items.is_empty() {
            let panel = self.shared.ctx.panel.clone();
            let tx_menu = tx.clone();
            more_btn.connect_clicked(move |btn| {
                let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
                menu.set_widget_name("focus-more-actions-menu");
                menu.set_margin_top(4);
                menu.set_margin_bottom(4);
                menu.set_margin_start(4);
                menu.set_margin_end(4);
                for (icon, label, msg) in &overflow_items {
                    menu.append(&build_more_menu_item(
                        icon,
                        label,
                        None,
                        None,
                        &panel,
                        &tx_menu,
                        msg.clone(),
                    ));
                }
                if !overflow_items.is_empty() && has_delete {
                    let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
                    sep.add_css_class("focus-open-apps-sep");
                    sep.set_margin_top(2);
                    sep.set_margin_bottom(2);
                    menu.append(&sep);
                }
                if has_delete {
                    menu.append(&build_more_menu_item(
                        "user-trash-symbolic",
                        "削除",
                        Some("Del"),
                        Some("focus-delete-menu-btn"),
                        &panel,
                        &tx_menu,
                        Msg::DeleteFocused,
                    ));
                }
                panel.open(btn, 0.0, f64::from(btn.height()), &menu);
            });
            actions.append(&more_slot);
        }
        actions
    }

    fn make_viewer_top_bar(
        &self,
        focused: &[Item],
        title: String,
        viewer_id_badge: Option<&gtk::Box>,
        edit_state: Option<&gtk::Widget>,
        toolbar: Option<&gtk::Box>,
        nav: Option<FocusNav>,
        kind: PreviewKind,
        mode: FocusPreviewMode,
        preview: bool,
    ) -> gtk::Box {
        let tx = &self.shared.ctx.tx;
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_widget_name("focus-viewer-bar");
        top.add_css_class("focus-viewer-bar");
        if let Some(badge) = viewer_id_badge {
            top.append(badge);
        }
        if let Some(state) = edit_state {
            top.append(state);
        }
        let title_widget = build_focus_title_widget(
            focused,
            title,
            "title-4",
            gtk::pango::EllipsizeMode::Middle,
            true,
            preview,
            tx,
        );
        top.append(&title_widget);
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

    fn action_bar_available_width(&self, layout: CardLayout) -> i32 {
        let root_w = self.root.width();
        match layout {
            CardLayout::FixedMedium => {
                let card_w = if root_w > 0 { root_w.min(560) } else { 560 };
                (card_w - 36).max(200)
            }
            CardLayout::Compact | CardLayout::Large | CardLayout::Viewer => {
                if root_w > 0 {
                    (root_w - 48).max(200)
                } else {
                    600
                }
            }
        }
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
        let viewer_id_badge = self.build_viewer_id_badge(focused);
        let toolbar = viewer.toolbar().clone();
        let top = self.make_viewer_top_bar(
            focused,
            title,
            viewer_id_badge.as_ref(),
            None,
            Some(&toolbar),
            nav,
            PreviewKind::Image,
            FocusPreviewMode::Large,
            preview,
        );
        top.add_css_class("focus-hud-bar");

        let actions_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        actions_bar.set_widget_name("focus-hud-actions");
        actions_bar.add_css_class("focus-hud-bar");
        let avail_w = self.action_bar_available_width(CardLayout::Viewer);
        actions_bar
            .append(&self.build_actions_row(
                focused, stage_pin, preview, false, avail_w,
            ));

        let nav_tx = nav.is_some().then(|| self.shared.ctx.tx.clone());
        let overlay = viewer.build_overlay(
            &top,
            &actions_bar,
            &[&self.nav_prev, &self.nav_next],
            nav_tx,
        );
        self.card.append(&overlay);
    }

    fn fill_preview_focus(&self, spec: PreviewFocusSpec<'_>) {
        let layout = if spec.mode == FocusPreviewMode::Large {
            CardLayout::Large
        } else {
            CardLayout::FixedMedium
        };
        self.apply_card_layout(layout);
        let top = self.make_viewer_top_bar(
            spec.focused,
            spec.title,
            None,
            spec.edit_state.as_ref(),
            spec.built.toolbar.as_ref(),
            spec.nav,
            spec.kind,
            spec.mode,
            spec.preview,
        );
        if spec.has_tab {
            let (_, tab_w, _, _) =
                self.focus_id_tab.measure(gtk::Orientation::Horizontal, -1);
            let pad_left = if layout == CardLayout::Large { 14 } else { 18 };
            top.set_margin_start(focus_top_bar_left_margin(tab_w, pad_left));
        }
        *self.active_editor.borrow_mut() = spec.built.editor;
        self.card.append(&top);
        self.card.append(&spec.built.body);
        let avail_w = self.action_bar_available_width(layout);
        self.card.append(&self.build_actions_row(
            spec.focused,
            spec.stage_pin,
            spec.preview,
            spec.editing,
            avail_w,
        ));
    }

    fn fill_icon_focus(&self, spec: IconFocusSpec<'_>) {
        let tx = &self.shared.ctx.tx;
        self.apply_card_layout(CardLayout::Compact);

        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_halign(gtk::Align::End);
        if let Some(state) = spec.edit_state {
            top.append(&state);
        }
        if let Some(nav) = spec.nav {
            top.append(&build_nav_pos_label(nav));
        }
        top.append(&build_close_button(tx));
        self.card.append(&top);

        let is_stack = spec.focused.len() > 1;
        let header = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let paths: Vec<_> = spec.focused.iter().filter_map(item_path).collect();
        let drag_title = spec.title.clone();
        if is_stack {
            let icon = stack_icon_widget(48);
            icon.set_halign(gtk::Align::Center);
            icon.set_widget_name("focus-stack-icon");
            dnd::drag_source(&icon, move |_| {
                (!paths.is_empty())
                    .then(|| (drag_title.clone(), dnd::files(&paths)))
            });
            header.append(&icon);
        } else {
            let icon = gtk::Image::from_icon_name(icon_name(spec.first));
            icon.set_pixel_size(48);
            icon.set_widget_name("focus-fallback-icon");
            dnd::drag_source(&icon, move |_| {
                (!paths.is_empty())
                    .then(|| (drag_title.clone(), dnd::files(&paths)))
            });
            header.append(&icon);
        }
        let title_widget = build_focus_title_widget(
            spec.focused,
            spec.title,
            "title-2",
            gtk::pango::EllipsizeMode::None,
            false,
            spec.preview,
            tx,
        );
        header.append(&title_widget);
        self.card.append(&header);
        if !spec.prop_badges.is_empty() {
            let props = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            props.set_widget_name("focus-type-props");
            props.add_css_class("focus-props");
            props.set_halign(gtk::Align::Center);
            for badge_text in spec.prop_badges {
                let badge = gtk::Label::new(Some(badge_text));
                badge.add_css_class("focus-prop-badge");
                props.append(&badge);
            }
            self.card.append(&props);
        }
        if spec.focused.len() == 1 {
            if let Some(hint) = meta_wildcard_hint(spec.first) {
                let lbl = gtk::Label::new(Some(hint));
                lbl.set_widget_name("focus-meta-hint");
                lbl.add_css_class("dim-label");
                lbl.set_halign(gtk::Align::Center);
                self.card.append(&lbl);
            }
        }
        if is_stack {
            let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
            for item in spec.focused {
                if let Some(msg) = member_focus_msg(item) {
                    let member = button(&item_title(item), tx, msg);
                    member.add_css_class("flat");
                    member.set_halign(gtk::Align::Start);
                    list.append(&member);
                }
            }
            let scroller = scrolled(&list, false);
            scroller.set_max_content_height(280);
            scroller.set_propagate_natural_height(true);
            self.card.append(&scroller);
        }
        let avail_w = self.action_bar_available_width(CardLayout::Compact);
        self.card.append(&self.build_actions_row(
            spec.focused,
            spec.stage_pin,
            spec.preview,
            false,
            avail_w,
        ));
    }

    pub(super) fn show_focus(&self, focused: &[Item], stage_pin: Option<bool>) {
        let preview = self.preview_bar.is_visible();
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
        let edit_req =
            self.edit_request.borrow().clone().filter(
                |req| matches!(focused, [only] if only.id == req.item_id),
            );
        let edit_key = edit_req.as_ref().map(|r| (r.item_id, r.generation));
        let state = (
            focused.to_vec(),
            stage_pin,
            prop_badges.clone(),
            preview,
            modes_map,
            enabled_map,
            nav,
            edit_key,
        );
        if *self.focused.borrow() == state {
            return;
        }
        self.focused.replace(state);
        self.clear_active_editor_timer();
        self.active_editor.borrow_mut().take();
        let has_focus = !focused.is_empty();
        set_class(&self.stack, "dimmed-bg", has_focus);
        self.stack.set_can_target(!has_focus);
        self.dimmer.set_visible(has_focus);
        clear(&self.card);
        *self.open_split_sync.borrow_mut() = None;
        *self.open_menu_sync.borrow_mut() = None;
        let Some(first) = focused.first() else {
            self.sync_focus_id_tab(&[], false);
            self.sync_side_nav(false, None);
            return;
        };
        self.sync_side_nav(true, nav);
        let title = match focused {
            [one] => item_title(one),
            many if many.iter().all(|i| i.item_kind == ItemKind::Tag) => {
                format!("タグスタック ({} 件)", many.len())
            }
            many if many.iter().all(|i| i.item_kind == ItemKind::Type) => {
                format!("Type スタック ({} 件)", many.len())
            }
            many => format!("アイテムスタック ({} 件)", many.len()),
        };

        if let Some(req) = edit_req {
            let has_tab = self.sync_focus_id_tab(focused, true);
            let (edit_state, dirty_dot) = build_edit_state_widget(
                focused,
                true,
                preview,
                &self.shared.ctx.tx,
            );
            let mode = self.mode_for(PreviewKind::Text);
            let source_path = item_path(first);
            let built = build_text_editor_preview(
                source_path.as_deref(),
                mode,
                &self.text_font_size,
                &self.shared.ctx.tx,
                TextEditInit {
                    item_id: req.item_id,
                    base_text: req.base_text,
                    restored_draft: req.restored_draft,
                    draft_store: req.draft_store,
                    dirty_dot: dirty_dot
                        .expect("editing state must supply dirty dot"),
                },
            );
            return self.fill_preview_focus(PreviewFocusSpec {
                focused,
                title,
                kind: PreviewKind::Text,
                mode,
                nav,
                built,
                stage_pin,
                preview,
                has_tab,
                edit_state,
                editing: true,
            });
        }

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
                self.sync_focus_id_tab(&[], false);
                return self.fill_image_viewer(
                    focused, title, nav, viewer, stage_pin, preview,
                );
            }
        }
        let has_tab = self.sync_focus_id_tab(focused, true);
        let (edit_state, _) = build_edit_state_widget(
            focused,
            false,
            preview,
            &self.shared.ctx.tx,
        );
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
                self.fill_preview_focus(PreviewFocusSpec {
                    focused,
                    title,
                    kind,
                    mode,
                    nav,
                    built,
                    stage_pin,
                    preview,
                    has_tab,
                    edit_state,
                    editing: false,
                });
            }
            _ => {
                self.fill_icon_focus(IconFocusSpec {
                    focused,
                    first,
                    title,
                    prop_badges: &prop_badges,
                    nav,
                    stage_pin,
                    preview,
                    edit_state,
                });
            }
        }
    }
}
