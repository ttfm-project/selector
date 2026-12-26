use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::dnd::{self, Payload, Zone};
use super::super::{
    func_icon, func_menu_content, replace_arrow_icon, resource_icon_image,
    set_class, Ctx,
};
use super::finder::Finder;
use super::selection::{
    sync_chip_classes, ChipEntry, ChipKind, SelectableChip, TypeChipEntry,
};
use crate::app::Msg;
use crate::model::query::{QueryChipStates, QueryFunc};
use crate::model::side_mode::{
    click_mode_key, click_mode_menu_label, click_mode_visual, func_key,
    next_click_mode, type_chip_text, ClickMods, SideModeState,
};
use crate::model::stage::{TagSelection, TypeSelection};
use crate::model::ui_prefs::{ClickMode, ClickModePrefs};

impl ClickMods {
    pub(super) fn from_state(state: gdk::ModifierType) -> Self {
        Self {
            ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
            alt: state.contains(gdk::ModifierType::ALT_MASK),
            shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        }
    }
}

pub(super) fn modifier_state_after_key(
    key: gdk::Key,
    state: gdk::ModifierType,
    pressed: bool,
) -> (bool, bool) {
    let mut ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let mut alt = state.contains(gdk::ModifierType::ALT_MASK);
    if matches!(key, gdk::Key::Control_L | gdk::Key::Control_R) {
        ctrl = pressed;
    }
    if matches!(
        key,
        gdk::Key::Alt_L | gdk::Key::Alt_R | gdk::Key::Meta_L | gdk::Key::Meta_R
    ) {
        alt = pressed;
    }
    (ctrl, alt)
}

fn sync_type_toggle_icon(btn: &gtk::ToggleButton, active: bool) {
    if btn.has_css_class("side-type-scissors") {
        return;
    }
    if let Some(stack) = btn.child().and_downcast::<gtk::Stack>() {
        let name = if active { "icon-on" } else { "icon-off" };
        stack.set_visible_child_name(name);
    }
}

fn build_type_toggle_button(ctx: &Ctx) -> gtk::ToggleButton {
    let btn = gtk::ToggleButton::new();
    btn.set_widget_name("side-type-toggle");
    btn.add_css_class("side-type-toggle");
    btn.add_css_class("flat");
    btn.set_valign(gtk::Align::Center);
    btn.set_tooltip_text(Some(
        "Type 表示に切り替え (ドラッグ中にドロップで Type 切り取り)",
    ));

    let stack = gtk::Stack::new();
    stack.set_hhomogeneous(true);
    stack.set_vhomogeneous(true);
    stack.set_transition_type(gtk::StackTransitionType::None);

    let icon_off = super::super::resource_icon_image(
        "typedtag-type-outline-symbolic.svg",
        "type-toggle-icon-off",
        22,
    );
    stack.add_named(&icon_off, Some("icon-off"));

    let icon_on = super::super::resource_icon_image(
        "typedtag-type-symbolic.svg",
        "type-toggle-icon-on",
        22,
    );
    stack.add_named(&icon_on, Some("icon-on"));

    let scissors = gtk::Image::from_icon_name("edit-cut-symbolic");
    scissors.set_widget_name("type-toggle-scissors");
    scissors.set_pixel_size(14);
    stack.add_named(&scissors, Some("scissors"));
    stack.set_visible_child_name("icon-off");
    btn.set_child(Some(&stack));

    dnd::drop_target(&btn, &ctx.tx, || Zone::SideTypeTab);

    let weak_btn = btn.downgrade();
    let weak_stack = stack.downgrade();
    dnd::on_active_drag_changed(move |payload| {
        let (Some(b), Some(s)) = (weak_btn.upgrade(), weak_stack.upgrade())
        else {
            return false;
        };
        let cut = payload.is_some_and(|p| dnd::extract_cut_types(p).is_some());
        let child = if cut {
            "scissors"
        } else if b.is_active() {
            "icon-on"
        } else {
            "icon-off"
        };
        s.set_visible_child_name(child);
        set_class(&b, "side-type-scissors", cut);
        true
    });

    btn
}

fn sync_click_button_visual(button: &gtk::Button, state: &SideModeState) {
    let focused = state.focus_active;
    let mode = state.effective_click_mode_current();
    let (label, class, tip) = click_mode_visual(mode, focused);
    if mode == ClickMode::Replace && !focused {
        button.set_child(Some(&replace_arrow_icon(14)));
    } else {
        button.set_label(label);
    }
    button.set_tooltip_text(Some(tip));
    set_class(button, "click-mode-or", class == Some("click-mode-or"));
    set_class(button, "click-mode-and", class == Some("click-mode-and"));
    set_class(button, "click-mode-diff", class == Some("click-mode-diff"));
    set_class(button, "click-mode-nest", class == Some("click-mode-nest"));
}

fn sync_func_button_visual(button: &gtk::Button, func: QueryFunc) {
    if let Some(icon) = func_icon(func, 14) {
        button.set_child(Some(&icon));
    } else {
        button.set_label(func.button_label());
    }
    set_class(button, "func-mode-active", func != QueryFunc::Id);
    let tip = match func {
        QueryFunc::Id => {
            "関数: なし (左クリックで切替 / 右クリックで一覧 / タグドロップでラップ)"
                .to_string()
        }
        other => format!(
            "関数: {} (1回使用で id に戻る / ドラッグでブロックを囲む)",
            other.menu_label()
        ),
    };
    button.set_tooltip_text(Some(&tip));
}

fn sync_func_chip_labels(
    func: QueryFunc,
    tag_chips: &[ChipEntry],
    type_chips: &[TypeChipEntry],
) {
    for entry in tag_chips {
        let display = func.display_chip(&entry.base_display);
        let tip = func.display_chip(&entry.base_tooltip);
        entry.compact.set_display(&display, &tip);
    }
    for entry in type_chips {
        let base = type_chip_text(&entry.tag_type);
        let display = func.display_chip(&base);
        entry.widget.set_label(&display);
        entry.widget.set_tooltip_text(Some(&display));
    }
}

fn build_func_button_widget() -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_widget_name("side-func-mode");
    btn.add_css_class("flat");
    btn.add_css_class("side-func-mode");
    btn.set_valign(gtk::Align::Center);
    sync_func_button_visual(&btn, QueryFunc::Id);
    btn
}

fn sync_random_button_visual(button: &gtk::Button, active: bool) {
    set_class(button, "random-mode-active", active);
    let tip = if active {
        "ランダム表示: ON (左クリックで通常順へ / 右クリックで再シャッフル)"
    } else {
        "ランダム表示: OFF (左クリックでランダム化)"
    };
    button.set_tooltip_text(Some(tip));
}

fn build_random_button_widget() -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_widget_name("side-random-button");
    btn.add_css_class("flat");
    btn.add_css_class("side-random-button");
    btn.set_valign(gtk::Align::Center);
    let icon = resource_icon_image("dice-symbolic.svg", "side-random-icon", 15);
    btn.set_child(Some(&icon));
    sync_random_button_visual(&btn, false);
    btn
}

fn sync_cycle_checkbox_sensitivity(
    checks: &[(ClickMode, gtk::CheckButton)],
    cycle: &[ClickMode],
) {
    let lock_last = cycle.len() <= 1;
    for (mode, cb) in checks {
        let only_one = lock_last && cycle.contains(mode);
        cb.set_sensitive(!only_one);
    }
}

pub(super) struct ModeControllerInit {
    pub(super) ctx: Ctx,
    pub(super) finder: Finder,
    pub(super) query_chips: Rc<RefCell<QueryChipStates>>,
    pub(super) tag_sel: Rc<RefCell<TagSelection>>,
    pub(super) type_sel: Rc<RefCell<TypeSelection>>,
    pub(super) tag_last_emitted: Rc<RefCell<Vec<ttfm::TypedTag>>>,
    pub(super) type_last_emitted: Rc<RefCell<Vec<ttfm::TagType>>>,
    pub(super) tag_chips: Rc<RefCell<Vec<ChipEntry>>>,
    pub(super) type_chips: Rc<RefCell<Vec<TypeChipEntry>>>,
}

struct ModeInner {
    state: RefCell<SideModeState>,
    syncing_toggle: Cell<bool>,
    type_toggle: gtk::ToggleButton,
    click_button: gtk::Button,
    func_button: gtk::Button,
    random_button: gtk::Button,
    clear_button: gtk::Button,
    finder: Finder,
    query_chips: Rc<RefCell<QueryChipStates>>,
    tag_sel: Rc<RefCell<TagSelection>>,
    type_sel: Rc<RefCell<TypeSelection>>,
    tag_last_emitted: Rc<RefCell<Vec<ttfm::TypedTag>>>,
    type_last_emitted: Rc<RefCell<Vec<ttfm::TagType>>>,
    tag_chips: Rc<RefCell<Vec<ChipEntry>>>,
    type_chips: Rc<RefCell<Vec<TypeChipEntry>>>,
    ctx: Ctx,
}

#[derive(Clone)]
pub(super) struct SideModeController {
    inner: Rc<ModeInner>,
}

#[derive(Clone)]
pub(super) struct WeakSideModeController(Weak<ModeInner>);

impl WeakSideModeController {
    pub(super) fn upgrade(&self) -> Option<SideModeController> {
        self.0.upgrade().map(|inner| SideModeController { inner })
    }
}

fn with_modes(weak: &Weak<ModeInner>, f: impl FnOnce(&SideModeController)) {
    if let Some(inner) = weak.upgrade() {
        f(&SideModeController { inner });
    }
}

impl SideModeController {
    pub(super) fn downgrade(&self) -> WeakSideModeController {
        WeakSideModeController(Rc::downgrade(&self.inner))
    }

    pub(super) fn new(init: ModeControllerInit) -> Self {
        let type_toggle = build_type_toggle_button(&init.ctx);

        let click_button = gtk::Button::new();
        click_button.set_widget_name("side-click-mode");
        click_button.add_css_class("flat");
        click_button.add_css_class("side-click-mode");
        click_button.set_valign(gtk::Align::Center);

        let func_button = build_func_button_widget();
        let random_button = build_random_button_widget();

        let clear_button = gtk::Button::from_icon_name("edit-clear-symbolic");
        clear_button.set_widget_name("side-clear-button");
        clear_button.add_css_class("flat");
        clear_button.add_css_class("side-clear-button");
        clear_button.set_valign(gtk::Align::Center);

        let ctrl = Self {
            inner: Rc::new(ModeInner {
                state: RefCell::new(SideModeState::default()),
                syncing_toggle: Cell::new(false),
                type_toggle,
                click_button,
                func_button,
                random_button,
                clear_button,
                finder: init.finder,
                query_chips: init.query_chips,
                tag_sel: init.tag_sel,
                type_sel: init.type_sel,
                tag_last_emitted: init.tag_last_emitted,
                type_last_emitted: init.type_last_emitted,
                tag_chips: init.tag_chips,
                type_chips: init.type_chips,
                ctx: init.ctx,
            }),
        };
        ctrl.sync_click_visual();
        ctrl.sync_clear();
        ctrl.wire_controls();
        ctrl
    }

    pub(super) fn type_toggle(&self) -> &gtk::ToggleButton {
        &self.inner.type_toggle
    }

    pub(super) fn click_button(&self) -> &gtk::Button {
        &self.inner.click_button
    }

    pub(super) fn func_button(&self) -> &gtk::Button {
        &self.inner.func_button
    }

    pub(super) fn random_button(&self) -> &gtk::Button {
        &self.inner.random_button
    }

    pub(super) fn clear_button(&self) -> &gtk::Button {
        &self.inner.clear_button
    }

    pub(super) fn random_seed(&self) -> Option<u64> {
        self.inner.state.borrow().random_seed
    }

    /// Reads Type/Tag mode directly from the GTK toggle button.
    pub(super) fn is_type_mode(&self) -> bool {
        self.inner.type_toggle.is_active()
    }

    pub(super) fn is_focused(&self) -> bool {
        self.inner.state.borrow().focus_active
    }

    pub(super) fn is_preview_readonly(&self) -> bool {
        self.inner.state.borrow().preview_readonly
    }

    pub(super) fn current_func(&self) -> QueryFunc {
        self.inner.state.borrow().func
    }

    pub(super) fn effective_func(&self) -> QueryFunc {
        let st = self.inner.state.borrow();
        if st.focus_active {
            QueryFunc::Id
        } else {
            st.func
        }
    }

    pub(super) fn effective_click_mode(&self, mods: ClickMods) -> ClickMode {
        self.inner.state.borrow().effective_click_mode(mods)
    }

    pub(super) fn sync_click_visual(&self) {
        sync_click_button_visual(
            &self.inner.click_button,
            &self.inner.state.borrow(),
        );
    }

    pub(super) fn sync_type_toggle(&self) {
        let desired = self.inner.state.borrow().is_type_mode();
        if self.inner.type_toggle.is_active() != desired {
            self.inner.syncing_toggle.set(true);
            self.inner.type_toggle.set_active(desired);
            self.inner.syncing_toggle.set(false);
        }
    }

    pub(super) fn sync_clear(&self) {
        let has_sel = !self.inner.tag_sel.borrow().is_empty()
            || !self.inner.type_sel.borrow().is_empty();
        let has_query = self.inner.query_chips.borrow().active;
        let (sensitive, tip) = self
            .inner
            .state
            .borrow()
            .clear_button_state(has_sel, has_query);
        self.inner.clear_button.set_sensitive(sensitive);
        self.inner.clear_button.set_tooltip_text(Some(tip));
    }

    fn sync_chip_styles_for<K, C>(
        &self,
        chips: &[C],
        sel: &crate::model::stage::ChipSelection<K>,
    ) where
        K: ChipKind,
        C: SelectableChip<K>,
    {
        let query = self.inner.query_chips.borrow();
        let filter = self.inner.finder.filter();
        let focused = self.is_focused();
        let func = self.effective_func();
        let use_selection = func == QueryFunc::Id;
        sync_chip_classes(
            chips,
            sel,
            focused,
            use_selection,
            |item| K::role_for(&query, func, item),
            |item| K::exact_in(&filter, item),
        );
    }

    pub(super) fn sync_all_styles(&self) {
        self.sync_chip_styles_for(
            &self.inner.tag_chips.borrow(),
            &self.inner.tag_sel.borrow(),
        );
        self.sync_chip_styles_for(
            &self.inner.type_chips.borrow(),
            &self.inner.type_sel.borrow(),
        );
        self.sync_clear();
    }

    pub(super) fn set_click_base(&self, mode: ClickMode) {
        self.inner.state.borrow_mut().set_click_base(mode);
        self.sync_click_visual();
        self.sync_type_toggle();
    }

    pub(super) fn apply_prefs(&self, prefs: ClickModePrefs) {
        self.inner.state.borrow_mut().apply_prefs(prefs);
        self.sync_click_visual();
        self.sync_type_toggle();
    }

    pub(super) fn set_modifiers(&self, ctrl: bool, alt: bool) {
        self.inner.state.borrow_mut().set_modifiers(ctrl, alt);
        self.sync_click_visual();
        self.sync_type_toggle();
    }

    fn apply_func_visual_update(&self, func: QueryFunc) {
        sync_func_button_visual(&self.inner.func_button, func);
        sync_func_chip_labels(
            func,
            &self.inner.tag_chips.borrow(),
            &self.inner.type_chips.borrow(),
        );
        self.sync_type_toggle();
        self.sync_all_styles();
    }

    pub(super) fn set_func(&self, func: QueryFunc) {
        if !self.inner.state.borrow_mut().set_func(func) {
            return;
        }
        self.apply_func_visual_update(func);
    }

    pub(super) fn consume_func_oneshot(&self) {
        if self.inner.state.borrow_mut().consume_func_oneshot() {
            self.apply_func_visual_update(QueryFunc::Id);
        }
    }

    pub(super) fn set_preview_readonly(&self, readonly: bool) -> bool {
        self.inner.state.borrow_mut().set_preview_readonly(readonly)
    }

    pub(super) fn set_focus_active(&self, focused: bool) -> Option<bool> {
        let eff = self.inner.state.borrow_mut().set_focus_active(focused)?;
        if eff.func_reset {
            sync_func_button_visual(&self.inner.func_button, QueryFunc::Id);
            sync_func_chip_labels(
                QueryFunc::Id,
                &self.inner.tag_chips.borrow(),
                &self.inner.type_chips.borrow(),
            );
            self.sync_all_styles();
        }
        self.sync_func_sensitivity();
        Some(eff.func_reset)
    }

    pub(super) fn sync_func_sensitivity(&self) {
        let st = self.inner.state.borrow();
        self.inner
            .func_button
            .set_sensitive(!st.focus_active && !st.preview_readonly);
    }

    fn clear_focus_selections_and_notify(&self) {
        self.inner.tag_sel.borrow_mut().clear();
        self.inner.type_sel.borrow_mut().clear();
        self.sync_all_styles();
        if !self.inner.tag_last_emitted.borrow().is_empty() {
            self.inner.tag_last_emitted.borrow_mut().clear();
            self.inner.ctx.tx.emit(Msg::TagSelectionChanged(Vec::new()));
        }
        if !self.inner.type_last_emitted.borrow().is_empty() {
            self.inner.type_last_emitted.borrow_mut().clear();
            self.inner
                .ctx
                .tx
                .emit(Msg::TypeSelectionChanged(Vec::new()));
        }
    }

    fn on_type_toggled(&self) {
        if !self.inner.syncing_toggle.get() {
            let active = self.inner.type_toggle.is_active();
            let effect =
                self.inner.state.borrow_mut().toggle_type_manual(active);
            if effect.click_reset {
                self.sync_click_visual();
            }
            if effect.func_reset {
                sync_func_button_visual(&self.inner.func_button, QueryFunc::Id);
                sync_func_chip_labels(
                    QueryFunc::Id,
                    &self.inner.tag_chips.borrow(),
                    &self.inner.type_chips.borrow(),
                );
                self.sync_all_styles();
            }
            self.sync_type_toggle();
            if self.inner.type_toggle.is_active() != active {
                return;
            }
        }
        let active = self.inner.type_toggle.is_active();
        set_class(&self.inner.type_toggle, "side-type-active", active);
        sync_type_toggle_icon(&self.inner.type_toggle, active);
        if self.is_focused() {
            self.clear_focus_selections_and_notify();
        }
        self.inner.ctx.tx.emit(Msg::Refresh);
    }

    fn on_clear_clicked(&self) {
        if self.is_preview_readonly() {
            return;
        }
        if self.is_focused() {
            self.clear_focus_selections_and_notify();
            return;
        }
        self.inner.tag_sel.borrow_mut().clear();
        self.inner.type_sel.borrow_mut().clear();
        self.inner.tag_last_emitted.borrow_mut().clear();
        self.inner.type_last_emitted.borrow_mut().clear();
        *self.inner.query_chips.borrow_mut() = QueryChipStates::default();
        self.sync_all_styles();
        self.inner.ctx.tx.emit(Msg::ClearSideQuery);
    }

    fn wire_controls(&self) {
        self.wire_func_button();
        self.wire_random_button();
        self.wire_click_button();

        let weak_t = Rc::downgrade(&self.inner);
        self.inner.type_toggle.connect_toggled(move |_| {
            with_modes(&weak_t, |m| m.on_type_toggled());
        });

        let weak_c = Rc::downgrade(&self.inner);
        self.inner.clear_button.connect_clicked(move |_| {
            with_modes(&weak_c, |m| m.on_clear_clicked());
        });
    }

    fn wire_click_button(&self) {
        let weak_click = Rc::downgrade(&self.inner);
        self.inner.click_button.connect_clicked(move |_| {
            with_modes(&weak_click, |m| {
                let next = {
                    let st = m.inner.state.borrow();
                    next_click_mode(
                        st.click_base,
                        st.focus_active,
                        &st.prefs.cycle,
                    )
                };
                m.set_click_base(next);
            });
        });

        let right_mode = gtk::GestureClick::new();
        right_mode.set_button(gdk::BUTTON_SECONDARY);
        let weak_menu = Rc::downgrade(&self.inner);
        right_mode.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            with_modes(&weak_menu, |m| m.open_click_mode_menu());
        });
        self.inner.click_button.add_controller(right_mode);
    }

    fn wire_func_button(&self) {
        let btn = &self.inner.func_button;
        let weak_drop = Rc::downgrade(&self.inner);
        dnd::drop_target(btn, &self.inner.ctx.tx, move || {
            let func = weak_drop
                .upgrade()
                .map_or(QueryFunc::Id, |m| m.state.borrow().func);
            Zone::SideFuncButton(func)
        });

        let weak_btn = btn.downgrade();
        let weak_ready = Rc::downgrade(&self.inner);
        dnd::on_active_drag_changed(move |payload| {
            let Some(b) = weak_btn.upgrade() else {
                return false;
            };
            let func = weak_ready
                .upgrade()
                .map_or(QueryFunc::Id, |m| m.state.borrow().func);
            let zone = Zone::SideFuncButton(func);
            let ready = payload.is_some_and(|p| {
                dnd::can_accept_drop(p, &zone, dnd::is_focus_active())
            });
            set_class(&b, "func-drop-ready", ready);
            true
        });

        let weak_click = Rc::downgrade(&self.inner);
        btn.connect_clicked(move |_| {
            with_modes(&weak_click, |m| {
                if !m.is_focused() {
                    m.set_func(m.current_func().next());
                }
            });
        });

        let right = gtk::GestureClick::new();
        right.set_button(gdk::BUTTON_SECONDARY);
        let weak_menu = Rc::downgrade(&self.inner);
        right.connect_pressed(move |gesture, _, _, _| {
            with_modes(&weak_menu, |m| {
                if !m.is_focused() {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    m.open_func_mode_menu();
                }
            });
        });
        btn.add_controller(right);

        let weak_drag = Rc::downgrade(&self.inner);
        dnd::drag_source(btn, move |_| {
            let inner = weak_drag.upgrade()?;
            let st = inner.state.borrow();
            if st.focus_active || st.func == QueryFunc::Id {
                return None;
            }
            let func = st.func;
            let label = func.button_label().to_string();
            Some((label, dnd::provider(Payload::Func(func), &[])))
        });
    }

    fn wire_random_button(&self) {
        let btn = &self.inner.random_button;
        let weak_click = Rc::downgrade(&self.inner);
        btn.connect_clicked(move |_| {
            with_modes(&weak_click, |m| {
                if m.is_preview_readonly() {
                    return;
                }
                let seed = m.inner.state.borrow_mut().toggle_random();
                sync_random_button_visual(
                    &m.inner.random_button,
                    seed.is_some(),
                );
                m.inner.ctx.tx.emit(Msg::Refresh);
            });
        });

        let right = gtk::GestureClick::new();
        right.set_button(gdk::BUTTON_SECONDARY);
        let weak_reroll = Rc::downgrade(&self.inner);
        right.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            with_modes(&weak_reroll, |m| {
                if m.is_preview_readonly() {
                    return;
                }
                let rerolled = m.inner.state.borrow_mut().reroll_random();
                if rerolled.is_some() {
                    sync_random_button_visual(&m.inner.random_button, true);
                    m.inner.ctx.tx.emit(Msg::Refresh);
                }
            });
        });
        btn.add_controller(right);
    }

    pub(super) fn bind_modifier_keys(&self, window: &impl IsA<gtk::Widget>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak_mod = Rc::downgrade(&self.inner);
        keys.connect_modifiers(move |_, mods| {
            with_modes(&weak_mod, |m| {
                m.set_modifiers(
                    mods.contains(gdk::ModifierType::CONTROL_MASK),
                    mods.contains(gdk::ModifierType::ALT_MASK),
                );
            });
            glib::Propagation::Proceed
        });
        let weak_press = Rc::downgrade(&self.inner);
        keys.connect_key_pressed(move |_, key, _, mods| {
            with_modes(&weak_press, |m| {
                let (ctrl, alt) = modifier_state_after_key(key, mods, true);
                m.set_modifiers(ctrl, alt);
            });
            glib::Propagation::Proceed
        });
        let weak_rel = Rc::downgrade(&self.inner);
        keys.connect_key_released(move |_, key, _, mods| {
            with_modes(&weak_rel, |m| {
                let (ctrl, alt) = modifier_state_after_key(key, mods, false);
                m.set_modifiers(ctrl, alt);
            });
        });
        window.add_controller(keys);
        if let Some(win) = window.dynamic_cast_ref::<gtk::Window>() {
            let weak_act = Rc::downgrade(&self.inner);
            win.connect_is_active_notify(move |w| {
                if !w.is_active() {
                    with_modes(&weak_act, |m| m.set_modifiers(false, false));
                }
            });
        }
    }

    pub(super) fn open_click_mode_menu(&self) {
        let (focused, prefs_now, base_now) = {
            let st = self.inner.state.borrow();
            (st.focus_active, st.prefs.clone(), st.click_base)
        };
        let grid = gtk::Grid::new();
        grid.set_widget_name("click-mode-menu-grid");
        grid.add_css_class("click-mode-menu-grid");
        grid.set_column_spacing(8);
        grid.set_row_spacing(4);

        for (col, title) in ["表示", "Ctrl", "Alt"].iter().enumerate() {
            let lbl = gtk::Label::new(Some(title));
            lbl.add_css_class("click-mode-menu-header");
            grid.attach(&lbl, col as i32, 0, 1, 1);
        }

        let mut ctrl_group: Option<gtk::CheckButton> = None;
        let mut alt_group: Option<gtk::CheckButton> = None;
        let mut checks_vec: Vec<(ClickMode, gtk::CheckButton)> = Vec::new();

        for (idx, mode) in ClickMode::ALL.into_iter().enumerate() {
            let row = (idx + 1) as i32;
            let key = click_mode_key(mode);
            let allowed_in_focus =
                !focused || matches!(mode, ClickMode::Replace | ClickMode::Or);

            let cycle_cb = gtk::CheckButton::new();
            cycle_cb.set_widget_name(&format!("click-mode-cycle-{key}"));
            cycle_cb.set_halign(gtk::Align::Center);
            cycle_cb.set_active(prefs_now.cycle.contains(&mode));
            checks_vec.push((mode, cycle_cb.clone()));

            let ctrl_rb = gtk::CheckButton::new();
            ctrl_rb.set_widget_name(&format!("click-mode-ctrl-{key}"));
            ctrl_rb.set_halign(gtk::Align::Center);
            if let Some(group) = &ctrl_group {
                ctrl_rb.set_group(Some(group));
            } else {
                ctrl_group = Some(ctrl_rb.clone());
            }
            ctrl_rb.set_active(prefs_now.ctrl == mode);

            let alt_rb = gtk::CheckButton::new();
            alt_rb.set_widget_name(&format!("click-mode-alt-{key}"));
            alt_rb.set_halign(gtk::Align::Center);
            if let Some(group) = &alt_group {
                alt_rb.set_group(Some(group));
            } else {
                alt_group = Some(alt_rb.clone());
            }
            alt_rb.set_active(prefs_now.alt == mode);

            let name_btn = if mode == ClickMode::Replace {
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                r.append(&replace_arrow_icon(14));
                r.append(&gtk::Label::new(Some("置換")));
                let btn = gtk::Button::new();
                btn.set_child(Some(&r));
                btn
            } else {
                gtk::Button::with_label(click_mode_menu_label(mode))
            };
            name_btn.set_widget_name(&format!("click-mode-name-{key}"));
            name_btn.add_css_class("flat");
            name_btn.set_halign(gtk::Align::Fill);
            if base_now == mode {
                name_btn.add_css_class("tag-chip-selected");
            }
            name_btn.set_sensitive(allowed_in_focus);
            let (weak_n, p_n) =
                (Rc::downgrade(&self.inner), self.inner.ctx.panel.clone());
            name_btn.connect_clicked(move |_| {
                with_modes(&weak_n, |m| m.set_click_base(mode));
                p_n.close();
            });

            let weak_ctrl = Rc::downgrade(&self.inner);
            ctrl_rb.connect_toggled(move |rb| {
                if !rb.is_active() {
                    return;
                }
                with_modes(&weak_ctrl, |m| {
                    let mut next = m.inner.state.borrow().prefs.clone();
                    if next.ctrl != mode {
                        next.ctrl = mode;
                        m.apply_prefs(next.clone());
                        m.inner.ctx.tx.emit(Msg::UpdateClickModePrefs(next));
                    }
                });
            });

            let weak_alt = Rc::downgrade(&self.inner);
            alt_rb.connect_toggled(move |rb| {
                if !rb.is_active() {
                    return;
                }
                with_modes(&weak_alt, |m| {
                    let mut next = m.inner.state.borrow().prefs.clone();
                    if next.alt != mode {
                        next.alt = mode;
                        m.apply_prefs(next.clone());
                        m.inner.ctx.tx.emit(Msg::UpdateClickModePrefs(next));
                    }
                });
            });

            grid.attach(&cycle_cb, 0, row, 1, 1);
            grid.attach(&ctrl_rb, 1, row, 1, 1);
            grid.attach(&alt_rb, 2, row, 1, 1);
            grid.attach(&name_btn, 3, row, 1, 1);
        }

        sync_cycle_checkbox_sensitivity(&checks_vec, &prefs_now.cycle);
        for (mode, cb) in &checks_vec {
            let mode = *mode;
            let weak_cm = Rc::downgrade(&self.inner);
            let all_checks = checks_vec.clone();
            cb.connect_toggled(move |check| {
                let active = check.is_active();
                with_modes(&weak_cm, |m| {
                    let mut next = m.inner.state.borrow().prefs.clone();
                    if active {
                        if !next.cycle.contains(&mode) {
                            next.cycle.push(mode);
                        }
                    } else {
                        if next.cycle.len() <= 1 && next.cycle.contains(&mode) {
                            check.set_active(true);
                            return;
                        }
                        next.cycle.retain(|item| *item != mode);
                    }
                    let normalized = next.normalized();
                    m.apply_prefs(normalized.clone());
                    sync_cycle_checkbox_sensitivity(
                        &all_checks,
                        &normalized.cycle,
                    );
                    m.inner.ctx.tx.emit(Msg::UpdateClickModePrefs(normalized));
                });
            });
        }

        let anchor = &self.inner.click_button;
        self.inner.ctx.panel.open(
            anchor,
            0.0,
            f64::from(anchor.height()),
            &grid,
        );
    }

    pub(super) fn open_func_mode_menu(&self) {
        if self.is_focused() {
            return;
        }
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        menu.set_widget_name("func-mode-menu");
        let current = self.current_func();
        for func in QueryFunc::ALL {
            let item = if let Some(row) = func_menu_content(func, 14) {
                let btn = gtk::Button::new();
                btn.set_child(Some(&row));
                btn
            } else {
                gtk::Button::with_label(func.menu_label())
            };
            item.set_widget_name(&format!("func-mode-item-{}", func_key(func)));
            item.add_css_class("flat");
            item.set_halign(gtk::Align::Fill);
            if func == current {
                item.add_css_class("tag-chip-selected");
            }
            let (weak_fm, panel) =
                (Rc::downgrade(&self.inner), self.inner.ctx.panel.clone());
            item.connect_clicked(move |_| {
                with_modes(&weak_fm, |m| m.set_func(func));
                panel.close();
            });
            menu.append(&item);
        }
        let anchor = &self.inner.func_button;
        self.inner.ctx.panel.open(
            anchor,
            0.0,
            f64::from(anchor.height()),
            &menu,
        );
    }
}
