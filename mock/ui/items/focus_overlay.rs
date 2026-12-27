mod actions;
mod cards;
mod open_apps;
mod title;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::{Item, ItemKind};

#[cfg(test)]
pub(in crate::ui::items) use self::actions::select_overflow_indices;
use self::cards::{IconFocusSpec, PreviewFocusSpec};
use self::title::build_edit_state_widget;
use super::super::dnd::{self, Zone};
use super::super::preview::{
    build_preview_body, build_text_editor_preview, PreparedImageViewer,
    TextEditInit,
};
use super::super::{ancestor, button, clear, set_class, Tx};
use super::Items;
use crate::app::Msg;
use crate::model::drafts::DraftStore;
use crate::model::open_apps::OpenAppPref;
use crate::model::preview::{
    clamp_text_font_size, focus_wheel_step, load_preview, side_nav_height,
    FocusNav, FocusPreviewMode, PreviewContent, PreviewKind,
};
use crate::model::tags::{
    focus_type_for_definition, item_path, item_title, type_property_badges,
};
use crate::model::ui_prefs::{focus_preview_enabled_in, focus_preview_mode_in};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::items) struct InlineEditRequest {
    pub item_id: ItemId,
    pub base_text: String,
    pub base_hash: u64,
    pub fingerprint: Option<String>,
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
        base_hash: u64,
        fingerprint: Option<String>,
        restored_draft: Option<String>,
        draft_store: DraftStore,
    ) {
        self.clear_active_editor_timer();
        let next_gen = self.edit_generation.get().wrapping_add(1);
        self.edit_generation.set(next_gen);
        *self.edit_request.borrow_mut() = Some(InlineEditRequest {
            item_id,
            base_text,
            base_hash,
            fingerprint,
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
        let edit_req = (!preview)
            .then(|| {
                self.edit_request.borrow().clone().filter(
                    |req| matches!(focused, [only] if only.id == req.item_id),
                )
            })
            .flatten();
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
        // Preserve live editor content and original base_hash across rebuilds
        // of the same editing session (e.g., tag edit, pin, nav, mode toggle).
        let preserved = edit_req.as_ref().and_then(|req| {
            let guard = self.active_editor.borrow();
            let ed = guard.as_ref()?;
            (ed.item_id == req.item_id && ed.generation == req.generation).then(
                || {
                    let live = ed.current_text();
                    let restored = (live != ed.base_text).then_some(live);
                    (
                        ed.base_text.clone(),
                        ed.base_hash,
                        ed.fingerprint.clone(),
                        restored,
                    )
                },
            )
        });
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

        if let Some(mut req) = edit_req {
            if let Some((base_text, base_hash, fingerprint, restored)) =
                preserved
            {
                req.base_text = base_text;
                req.base_hash = base_hash;
                req.fingerprint = fingerprint;
                req.restored_draft = restored;
                *self.edit_request.borrow_mut() = Some(req.clone());
            }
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
                    base_hash: req.base_hash,
                    fingerprint: req.fingerprint,
                    generation: req.generation,
                    restored_draft: req.restored_draft,
                    draft_store: req.draft_store,
                    dirty_dot: dirty_dot.unwrap_or_else(|| {
                        gtk::Box::new(gtk::Orientation::Horizontal, 0)
                    }),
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
