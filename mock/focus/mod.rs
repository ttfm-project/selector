mod actions;
mod cards;
pub mod drafts;
mod image_view;
pub mod model;
pub mod open_apps;
mod open_menu;
pub mod preview;
pub mod tag_area;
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
use ttfm::{Item, TypedTag};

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
use self::tag_area::model::{
    compute_card_left_x, focus_nav_gutter, FocusTagViewMode, StowedOverrides,
    END_CAP_W, TAG_PANEL_MIN_WIDTH, TOGGLE_STRIP_WIDTH,
};
use self::tag_area::FocusTagArea;
use self::text_view::ActiveTextEditor;
use self::title::build_edit_state_widget;
use self::widgets::{
    build_preview_body, build_text_editor_preview, PreparedImageViewer,
    TextEditInit,
};
use crate::app::Msg;
use crate::domain::prefs::focus_preview_enabled_in;
use crate::domain::tags::{item_path, item_title};
use crate::domain::{QueryCompleter, TagCatalog};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FocusItemRenderKey {
    id: ItemId,
    kind: ttfm::ItemKind,
    title: String,
    path: Option<std::path::PathBuf>,
    icon: &'static str,
    def_kind: Option<crate::domain::tags::DefItemKind>,
    itemfile: Option<String>,
    itemdata: Option<String>,
    mtime: Option<String>,
    size: Option<String>,
    extension: Option<String>,
    itemfile_type: Option<String>,
    definition: Option<String>,
    has_user_name: bool,
}

impl FocusItemRenderKey {
    pub(super) fn from_item(item: &Item) -> Self {
        use ttfm::types::SType;
        use ttfm::{Origin, TagType};
        let has_user_name = item.tags.entries.iter().any(|e| {
            e.origin == Origin::User
                && e.typed_tag.tag_type() == TagType::Base(SType::Name)
        });
        Self {
            id: item.id,
            kind: item.item_kind,
            title: item_title(item),
            path: item_path(item),
            icon: crate::domain::tags::icon_name(item),
            def_kind: crate::domain::tags::effective_def_kind(item),
            itemfile: crate::domain::tags::tag_value(item, SType::Itemfile),
            itemdata: crate::domain::tags::tag_value(item, SType::Itemdata),
            mtime: crate::domain::tags::tag_value(item, SType::Mtime),
            size: crate::domain::tags::tag_value(item, SType::Size),
            extension: crate::domain::tags::tag_value(item, SType::Extension),
            itemfile_type: crate::domain::tags::tag_value(
                item,
                SType::ItemfileType,
            ),
            definition: crate::domain::tags::tag_value(item, SType::Definition),
            has_user_name,
        }
    }
}

pub(super) type FocusRenderState = (
    Vec<FocusItemRenderKey>,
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
            || w.has_css_class("focus-card-frame")
            || w.has_css_class("fc-attach-slot")
            || w.has_css_class("fc-tag-panel")
            || w.has_css_class("fc-collapsed-tab")
            || w.has_css_class("fc-resize-handle")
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
    pub tag_area: FocusTagArea,
    pub(in crate::focus) focus_id_tab: gtk::Box,
    pub(in crate::focus) focus_id_copy: Rc<RefCell<Option<String>>>,
    pub nav_prev: gtk::Button,
    pub nav_next: gtk::Button,
    pub(in crate::focus) host_width: Cell<i32>,
    pub(in crate::focus) card_layout: Rc<Cell<CardLayout>>,
    pub(in crate::focus) reflow: Rc<RefCell<Option<Rc<dyn Fn(i32) -> bool>>>>,
    pub(in crate::focus) last_reflow_w: Rc<Cell<i32>>,
    pub(in crate::focus) pending_reflow: Rc<Cell<Option<i32>>>,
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
    pub(in crate::focus) title_edit_trigger: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    pub(in crate::focus) focused: RefCell<FocusRenderState>,
}

#[allow(clippy::too_many_arguments)]
fn focus_shell_position(
    card: &gtk::Box,
    tag_area: &FocusTagArea,
    layout: CardLayout,
    ov_w: i32,
    ov_h: i32,
    nav_visible: bool,
    resize_pinned_x: &Cell<Option<i32>>,
    last_stage_x: &Cell<i32>,
) -> Option<gdk::Rectangle> {
    let collapsed_attach_w = TOGGLE_STRIP_WIDTH + END_CAP_W;
    let gutter = focus_nav_gutter(ov_w, nav_visible);
    let stage_w = (ov_w - gutter * 2).max(1);
    let (card_w, h) = match layout {
        CardLayout::Large | CardLayout::Viewer => return None,
        CardLayout::FixedMedium => {
            let (base_w, target_h) = focus_medium_card_size(ov_w, ov_h);
            let cw = if gutter == 0 {
                let can_expand =
                    base_w + collapsed_attach_w + TAG_PANEL_MIN_WIDTH <= ov_w;
                let force_col = ov_w < 520 || !can_expand;
                if force_col && base_w + collapsed_attach_w > ov_w {
                    (ov_w - collapsed_attach_w - 1).max(200)
                } else {
                    base_w
                }
            } else {
                let min_card_w =
                    crate::focus::model::FOCUS_TOOLBAR_MIN_CARD_WIDTH.max(460);
                let can_expand_in_stage =
                    min_card_w + collapsed_attach_w + TAG_PANEL_MIN_WIDTH
                        <= stage_w;
                let force_col = ov_w < 520 || !can_expand_in_stage;
                if !force_col {
                    let max_pw_budget =
                        (stage_w - min_card_w - collapsed_attach_w)
                            .max(TAG_PANEL_MIN_WIDTH);
                    let desired_pw =
                        tag_area.desired_panel_width(max_pw_budget);
                    base_w
                        .min(
                            (stage_w - collapsed_attach_w - desired_pw)
                                .max(min_card_w),
                        )
                        .min((stage_w - collapsed_attach_w).max(200))
                } else {
                    base_w.min((stage_w - collapsed_attach_w).max(200))
                }
            };
            if card.width_request() != cw {
                card.set_size_request(cw, -1);
            }
            let (min_h, _, _, _) = card.measure(gtk::Orientation::Vertical, cw);
            (cw, target_h.max(min_h))
        }
        CardLayout::Compact => {
            let (min_w, nat_w, _, _) =
                card.measure(gtk::Orientation::Horizontal, -1);
            let bound_w = if gutter > 0 { stage_w } else { ov_w };
            let base_cw = focus_compact_card_width(bound_w, nat_w);
            let can_expand =
                base_cw + collapsed_attach_w + TAG_PANEL_MIN_WIDTH <= bound_w;
            let force_col = ov_w < 520 || !can_expand;
            let avail = if force_col {
                (bound_w - collapsed_attach_w).max(1)
            } else {
                (bound_w - collapsed_attach_w - TAG_PANEL_MIN_WIDTH).max(1)
            };
            let cw =
                focus_compact_card_width(avail, nat_w).max(min_w.min(avail));
            if card.width_request() != cw {
                card.set_size_request(cw, -1);
            }
            let (min_h, nat_h, _, _) =
                card.measure(gtk::Orientation::Vertical, cw);
            let max_h = (ov_h - FOCUS_CARD_FRAME_MARGIN * 2).max(1);
            (cw, nat_h.min(max_h).max(min_h))
        }
    };
    let can_expand =
        card_w + collapsed_attach_w + TAG_PANEL_MIN_WIDTH <= stage_w;
    let force_col = ov_w < 520 || !can_expand;
    let margin = if gutter > 0 {
        0
    } else {
        FOCUS_CARD_FRAME_MARGIN
    };
    let max_panel_w = (stage_w - margin - card_w - collapsed_attach_w)
        .max(TAG_PANEL_MIN_WIDTH);
    let attach_w = tag_area.set_panel_geometry(force_col, max_panel_w, h);
    let total_w = card_w + attach_w;
    let collapsed_w = card_w + collapsed_attach_w;
    let expanded_w = collapsed_w + tag_area.desired_panel_width(max_panel_w);
    let pinned_x = if tag_area.is_width_resizing() {
        let px = resize_pinned_x.get().unwrap_or_else(|| {
            let cur = last_stage_x.get();
            resize_pinned_x.set(Some(cur));
            cur
        });
        Some(px)
    } else {
        resize_pinned_x.set(None);
        None
    };
    let stage_x = compute_card_left_x(
        stage_w,
        collapsed_w,
        expanded_w,
        total_w,
        force_col,
        pinned_x,
    );
    if pinned_x.is_none() {
        last_stage_x.set(stage_x);
    }
    let x = gutter + stage_x;
    let y = ((ov_h - h) / 2).max(0);
    Some(gdk::Rectangle::new(x, y, total_w, h))
}

fn schedule_focus_reflow(
    dimmer: &gtk::Overlay,
    reflow: &Rc<RefCell<Option<Rc<dyn Fn(i32) -> bool>>>>,
    last_reflow_w: &Rc<Cell<i32>>,
    pending_reflow: &Rc<Cell<Option<i32>>>,
    reflow_w: i32,
) {
    if reflow_w == last_reflow_w.get() {
        return;
    }
    last_reflow_w.set(reflow_w);
    if pending_reflow.replace(Some(reflow_w)).is_some() {
        return;
    }
    let dim_w = dimmer.downgrade();
    let cb_slot = reflow.clone();
    let pending = pending_reflow.clone();
    glib::idle_add_local_once(move || {
        let Some(latest) = pending.take() else {
            return;
        };
        let Some(cb) = cb_slot.borrow().clone() else {
            return;
        };
        if cb(latest) {
            if let Some(dim) = dim_w.upgrade() {
                dim.queue_allocate();
            }
        }
    });
}

fn focus_layer(
    overlay: &gtk::Overlay,
    shell_ctx: &UiShell,
    catalog: Rc<dyn TagCatalog>,
    focus_nav: &Rc<Cell<Option<FocusNav>>>,
    card_layout: &Rc<Cell<CardLayout>>,
    reflow: &Rc<RefCell<Option<Rc<dyn Fn(i32) -> bool>>>>,
    last_reflow_w: &Rc<Cell<i32>>,
    pending_reflow: &Rc<Cell<Option<i32>>>,
) -> (
    gtk::Overlay,
    gtk::Overlay,
    gtk::Box,
    FocusTagArea,
    gtk::Box,
    Rc<RefCell<Option<String>>>,
    gtk::Button,
    gtk::Button,
) {
    let tx = &shell_ctx.tx;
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
    let card_frame = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    card_frame.set_widget_name("focus-card-frame");
    card_frame.add_css_class("focus-card-frame");
    card_frame.set_halign(gtk::Align::Fill);
    card_frame.set_valign(gtk::Align::Fill);
    card_frame.set_vexpand(true);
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
    let tag_area = FocusTagArea::new(shell_ctx, catalog);
    tag_area.bind_card_body(&card);
    let dim_layout = dimmer.downgrade();
    tag_area.set_on_layout_change(Rc::new(move || {
        if let Some(dim) = dim_layout.upgrade() {
            dim.queue_allocate();
        }
    }));
    card_frame.append(&card);
    card_frame.append(&tag_area.root);
    shell.set_child(Some(&card_frame));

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
    let reflow_pos = reflow.clone();
    let last_pos = last_reflow_w.clone();
    let pending_pos = pending_reflow.clone();
    let card_pos = card.clone();
    let tag_area_pos = tag_area.clone();
    let resize_pinned_x = Rc::new(Cell::new(None));
    let last_stage_x = Rc::new(Cell::new(0));
    dimmer.connect_get_child_position(move |ov, widget| {
        let (ov_w, ov_h) = (ov.width(), ov.height());
        if ov_w <= 0 || ov_h <= 0 {
            return None;
        }
        if widget == &shell_w {
            let layout = layout_pos.get();
            let nav_visible = prev_w.get_visible() || next_w.get_visible();
            let rect = focus_shell_position(
                &card_pos,
                &tag_area_pos,
                layout,
                ov_w,
                ov_h,
                nav_visible,
                &resize_pinned_x,
                &last_stage_x,
            );
            let reflow_w = match layout {
                CardLayout::FixedMedium => card_pos.width_request().max(1),
                CardLayout::Compact => {
                    (ov_w - FOCUS_CARD_FRAME_MARGIN * 2).max(1)
                }
                CardLayout::Large | CardLayout::Viewer => ov_w,
            };
            schedule_focus_reflow(
                ov,
                &reflow_pos,
                &last_pos,
                &pending_pos,
                reflow_w,
            );
            return rect;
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
    (
        dimmer, shell, card, tag_area, id_tab, id_copy, nav_prev, nav_next,
    )
}

impl FocusOverlay {
    pub fn new(
        overlay: &gtk::Overlay,
        shell: &UiShell,
        catalog: Rc<dyn TagCatalog>,
    ) -> Self {
        let focus_nav = Rc::new(Cell::default());
        let card_layout = Rc::new(Cell::new(CardLayout::Compact));
        let reflow: Rc<RefCell<Option<Rc<dyn Fn(i32) -> bool>>>> =
            Rc::default();
        let last_reflow_w = Rc::new(Cell::new(0));
        let pending_reflow = Rc::new(Cell::new(None));
        let (
            dimmer,
            focus_shell,
            card,
            tag_area,
            focus_id_tab,
            focus_id_copy,
            nav_prev,
            nav_next,
        ) = focus_layer(
            overlay,
            shell,
            catalog,
            &focus_nav,
            &card_layout,
            &reflow,
            &last_reflow_w,
            &pending_reflow,
        );
        Self {
            shell: shell.clone(),
            dimmer,
            focus_shell,
            card,
            tag_area,
            focus_id_tab,
            focus_id_copy,
            nav_prev,
            nav_next,
            host_width: Cell::new(0),
            card_layout,
            reflow,
            last_reflow_w,
            pending_reflow,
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
            title_edit_trigger: Rc::default(),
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

    pub fn set_tag_area_completer(&self, completer: Rc<dyn QueryCompleter>) {
        self.tag_area.set_completer(completer);
    }

    pub fn sync_tag_area_prefs(
        &self,
        view_mode: FocusTagViewMode,
        collapsed: bool,
        manual_width: Option<i32>,
        manual_stowed_height: Option<i32>,
        stowed_overrides: StowedOverrides,
    ) {
        self.tag_area.sync_prefs(
            view_mode,
            collapsed,
            manual_width,
            manual_stowed_height,
            stowed_overrides,
        );
    }

    pub fn sync_tag_area_tags(
        &self,
        tags: &[(TypedTag, usize)],
        target_count: usize,
        readonly: bool,
        can_mutate: bool,
    ) {
        self.tag_area
            .sync_tags(tags, target_count, readonly, can_mutate);
        self.dimmer.queue_allocate();
    }

    #[cfg(test)]
    pub fn visible_tag_keys_for_test(&self) -> Vec<String> {
        self.tag_area.visible_tag_keys_for_test()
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

    pub fn start_title_edit(&self) -> bool {
        let trigger = self.title_edit_trigger.borrow().clone();
        let Some(trigger) = trigger else {
            return false;
        };
        trigger();
        true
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
        let edit_key = (!preview)
            .then(|| {
                self.edit_request.borrow().as_ref().and_then(|req| {
                    matches!(focused, [only] if only.id == req.item_id)
                        .then_some((req.item_id, req.generation))
                })
            })
            .flatten();
        let render_keys: Vec<FocusItemRenderKey> =
            focused.iter().map(FocusItemRenderKey::from_item).collect();
        let state = (
            render_keys,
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
        let edit_req =
            edit_key.and_then(|_| self.edit_request.borrow().clone());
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
        *self.reflow.borrow_mut() = None;
        self.last_reflow_w.set(0);
        self.pending_reflow.set(None);
        *self.open_split_sync.borrow_mut() = None;
        *self.open_menu_sync.borrow_mut() = None;
        *self.title_edit_trigger.borrow_mut() = None;
        let Some(first) = focused.first() else {
            self.sync_focus_id_tab(&[], false);
            self.sync_side_nav(false, None);
            return false;
        };
        self.sync_side_nav(true, nav);
        let title = match focused {
            [one] => item_title(one),
            many if many.iter().all(|i| {
                crate::domain::tags::effective_def_kind(i)
                    == Some(crate::domain::tags::DefItemKind::Tag)
            }) =>
            {
                format!("タグスタック ({} 件)", many.len())
            }
            many if many.iter().all(|i| {
                crate::domain::tags::effective_def_kind(i)
                    == Some(crate::domain::tags::DefItemKind::Type)
            }) =>
            {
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
