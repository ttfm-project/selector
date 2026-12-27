mod actions;
mod cards;
pub mod drafts;
mod image_view;
pub mod model;
pub mod open_apps;
mod open_menu;
pub mod preview;
mod text_view;
mod title;
pub mod widgets;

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
pub(crate) use self::actions::select_overflow_indices;
use self::cards::{CardLayout, IconFocusSpec, PreviewFocusSpec};
use self::drafts::DraftStore;
use self::model::{
    focus_compact_card_width, focus_medium_card_size, FOCUS_CARD_FRAME_MARGIN,
};
use self::open_apps::OpenAppPref;
use self::preview::TEXT_FONT_SIZE_DEFAULT;
use self::preview::{
    clamp_text_font_size, focus_wheel_step, load_preview_with_editability,
    side_nav_height, Editability, FocusNav, FocusPreviewMode, PreviewContent,
    PreviewKind,
};
use self::text_view::ActiveTextEditor;
use self::title::build_edit_state_widget;
use self::widgets::{
    build_preview_body, build_text_editor_preview, PreparedImageViewer,
    TextEditInit,
};
use crate::app::Msg;
use crate::domain::prefs::focus_preview_enabled_in;
use crate::domain::tags::{item_path, item_title};
use crate::kit::dnd::{self, Zone};
use crate::kit::UiShell;
use crate::kit::{ancestor, button, clear, Tx};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::focus) struct InlineEditRequest {
    pub item_id: ItemId,
    pub base_text: String,
    pub base_hash: u64,
    pub fingerprint: Option<String>,
    pub restored_draft: Option<String>,
    pub draft_store: DraftStore,
    pub generation: u64,
}

pub type OpenOverridesSync = Rc<dyn Fn(&BTreeMap<String, OpenAppPref>)>;

pub(super) type FocusRenderState = (
    Vec<Item>,
    Option<bool>,
    Vec<String>,
    bool,
    FocusPreviewMode,
    BTreeMap<String, bool>,
    Option<FocusNav>,
    Option<(ItemId, u64)>,
);

pub(crate) fn focus_top_bar_left_margin(tab_w: i32, card_pad_left: i32) -> i32 {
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

/// Independent focus card overlay owning all focus UI widgets and state.
pub struct FocusOverlay {
    pub(in crate::focus) shell: UiShell,
    pub dimmer: gtk::Overlay,
    pub(in crate::focus) focus_shell: gtk::Overlay,
    pub card: gtk::Box,
    pub(in crate::focus) focus_id_tab: gtk::Box,
    pub(in crate::focus) focus_id_copy: Rc<RefCell<Option<String>>>,
    pub nav_prev: gtk::Button,
    pub nav_next: gtk::Button,
    pub(in crate::focus) host_width: Cell<i32>,
    pub(in crate::focus) card_layout: Rc<Cell<CardLayout>>,
    pub(in crate::focus) preview_mode: Cell<FocusPreviewMode>,
    pub(in crate::focus) preview_enabled: RefCell<BTreeMap<String, bool>>,
    pub(in crate::focus) text_font_size: Rc<Cell<u16>>,
    pub(in crate::focus) focus_nav: Rc<Cell<Option<FocusNav>>>,
    pub(in crate::focus) open_app_overrides:
        Rc<RefCell<BTreeMap<String, OpenAppPref>>>,
    pub(in crate::focus) open_split_sync:
        Rc<RefCell<Option<OpenOverridesSync>>>,
    pub(in crate::focus) open_menu_sync: Rc<RefCell<Option<OpenOverridesSync>>>,
    pub(in crate::focus) edit_request: RefCell<Option<InlineEditRequest>>,
    pub(in crate::focus) edit_generation: Cell<u64>,
    pub(in crate::focus) active_editor: Rc<RefCell<Option<ActiveTextEditor>>>,
    pub(in crate::focus) focused: RefCell<FocusRenderState>,
}

fn focus_shell_position(
    widget: &gtk::Widget,
    layout: CardLayout,
    ov_w: i32,
    ov_h: i32,
) -> Option<gdk::Rectangle> {
    let (w, h) = match layout {
        CardLayout::Large | CardLayout::Viewer => return None,
        CardLayout::FixedMedium => {
            let (min_w, _, _, _) =
                widget.measure(gtk::Orientation::Horizontal, -1);
            let (target_w, target_h) = focus_medium_card_size(ov_w, ov_h);
            let w = target_w.max(min_w);
            let (min_h, _, _, _) =
                widget.measure(gtk::Orientation::Vertical, w);
            (w, target_h.max(min_h))
        }
        CardLayout::Compact => {
            let (min_w, nat_w, _, _) =
                widget.measure(gtk::Orientation::Horizontal, -1);
            let w = focus_compact_card_width(ov_w, nat_w).max(min_w);
            let (min_h, nat_h, _, _) =
                widget.measure(gtk::Orientation::Vertical, w);
            let max_h = (ov_h - FOCUS_CARD_FRAME_MARGIN * 2).max(1);
            (w, nat_h.min(max_h).max(min_h))
        }
    };
    let x = ((ov_w - w) / 2).max(0);
    let y = ((ov_h - h) / 2).max(0);
    Some(gdk::Rectangle::new(x, y, w, h))
}

fn focus_layer(
    overlay: &gtk::Overlay,
    tx: &Tx,
    focus_nav: &Rc<Cell<Option<FocusNav>>>,
    card_layout: &Rc<Cell<CardLayout>>,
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
    dimmer.set_child(Some(&host));
    let shell = gtk::Overlay::new();
    shell.set_widget_name("focus-card-shell");
    shell.add_css_class("focus-card-shell");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("focus-card");
    card.set_halign(gtk::Align::Fill);
    card.set_valign(gtk::Align::Fill);
    card.set_vexpand(true);
    card.set_size_request(-1, -1);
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

    dimmer.add_overlay(&shell);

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
    let shell_w: gtk::Widget = shell.clone().upcast();
    let prev_w: gtk::Widget = nav_prev.clone().upcast();
    let next_w: gtk::Widget = nav_next.clone().upcast();
    let layout_pos = card_layout.clone();
    dimmer.connect_get_child_position(move |ov, widget| {
        let (ov_w, ov_h) = (ov.width(), ov.height());
        if ov_w <= 0 || ov_h <= 0 {
            return None;
        }
        if widget == &shell_w {
            return focus_shell_position(widget, layout_pos.get(), ov_w, ov_h);
        }
        let is_next = if widget == &prev_w {
            false
        } else if widget == &next_w {
            true
        } else {
            return None;
        };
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

impl FocusOverlay {
    pub fn new(overlay: &gtk::Overlay, shell: &UiShell) -> Self {
        let focus_nav = Rc::new(Cell::default());
        let card_layout = Rc::new(Cell::new(CardLayout::Compact));
        let (
            dimmer,
            focus_shell,
            card,
            focus_id_tab,
            focus_id_copy,
            nav_prev,
            nav_next,
        ) = focus_layer(overlay, &shell.tx, &focus_nav, &card_layout);
        Self {
            shell: shell.clone(),
            dimmer,
            focus_shell,
            card,
            focus_id_tab,
            focus_id_copy,
            nav_prev,
            nav_next,
            host_width: Cell::new(0),
            card_layout,
            preview_mode: Cell::new(FocusPreviewMode::Medium),
            preview_enabled: RefCell::default(),
            text_font_size: Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT)),
            focus_nav,
            open_app_overrides: Rc::default(),
            open_split_sync: Rc::default(),
            open_menu_sync: Rc::default(),
            edit_request: RefCell::default(),
            edit_generation: Cell::new(0),
            active_editor: Rc::default(),
            focused: RefCell::default(),
        }
    }

    pub fn set_focus_preview_mode(&self, mode: FocusPreviewMode) {
        self.preview_mode.set(mode);
    }

    #[cfg(test)]
    pub fn focus_preview_mode(&self) -> FocusPreviewMode {
        self.preview_mode.get()
    }

    pub fn set_focus_preview_enabled(&self, enabled: &BTreeMap<String, bool>) {
        if *self.preview_enabled.borrow() == *enabled {
            return;
        }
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

    fn is_enabled_for(&self, kind: PreviewKind) -> bool {
        focus_preview_enabled_in(&self.preview_enabled.borrow(), kind)
    }

    pub fn show_focus(
        &self,
        focused: &[Item],
        stage_pin: Option<bool>,
        prop_badges: &[String],
        delete_preview: bool,
        host_width: i32,
    ) -> bool {
        self.host_width.set(host_width);
        if focused.is_empty() {
            self.preview_mode.set(FocusPreviewMode::Medium);
        }
        let preview = delete_preview;
        let prop_badges = prop_badges.to_vec();
        let active_mode = self.preview_mode.get();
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
            active_mode,
            enabled_map,
            nav,
            edit_key,
        );
        if *self.focused.borrow() == state {
            return !focused.is_empty();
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
        self.dimmer.set_visible(has_focus);
        clear(&self.card);
        *self.open_split_sync.borrow_mut() = None;
        *self.open_menu_sync.borrow_mut() = None;
        let Some(first) = focused.first() else {
            self.sync_focus_id_tab(&[], false);
            self.sync_side_nav(false, None);
            return false;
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
                &Editability::Editable,
                &self.shell.tx,
            );
            let mode = active_mode;
            let source_path = item_path(first);
            let built = build_text_editor_preview(
                source_path.as_deref(),
                mode,
                &self.text_font_size,
                &self.shell.tx,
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
            self.fill_preview_focus(PreviewFocusSpec {
                focused,
                title,
                mode,
                nav,
                built,
                stage_pin,
                preview,
                has_tab,
                edit_state,
                editing: true,
                editability: &Editability::Editable,
            });
            return true;
        }

        let (content, editability) = if focused.len() == 1 {
            load_preview_with_editability(first)
        } else {
            (PreviewContent::None, Editability::NotApplicable)
        };
        let kind = content.kind().filter(|k| self.is_enabled_for(*k));
        let mode = kind.map(|_| active_mode).unwrap_or_default();
        if let (
            Some(_),
            PreviewContent::Image { path },
            FocusPreviewMode::Large,
        ) = (kind, &content, mode)
        {
            if let Some(viewer) = PreparedImageViewer::prepare(path) {
                self.sync_focus_id_tab(&[], false);
                self.fill_image_viewer(
                    focused,
                    title,
                    nav,
                    viewer,
                    stage_pin,
                    preview,
                    &editability,
                );
                return true;
            }
        }
        let has_tab = self.sync_focus_id_tab(focused, true);
        let (edit_state, _) = build_edit_state_widget(
            focused,
            false,
            preview,
            &editability,
            &self.shell.tx,
        );
        let image_drag =
            (focused.len() == 1).then(|| (first.id, title.clone()));
        let built = kind.and_then(|_| {
            build_preview_body(
                &content,
                mode,
                image_drag,
                &self.text_font_size,
                &self.shell.tx,
            )
        });
        match (kind, built) {
            (Some(_), Some(built)) => {
                self.fill_preview_focus(PreviewFocusSpec {
                    focused,
                    title,
                    mode,
                    nav,
                    built,
                    stage_pin,
                    preview,
                    has_tab,
                    edit_state,
                    editing: false,
                    editability: &editability,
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
                    editability: &editability,
                });
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
