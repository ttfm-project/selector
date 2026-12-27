use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::finder::Finder;
use super::mode_bar::{
    build_func_button_widget, build_random_button_widget,
    build_type_toggle_button, sync_click_button_visual,
    sync_func_button_visual, sync_func_chip_labels, sync_random_button_visual,
    sync_type_toggle_visual, wire_type_toggle_scissors,
};
use super::mode_model::{
    next_click_mode, ClickMods, SideModeState, SideViewMode,
};
use super::selection::{
    sync_chip_classes, ChipEntry, ChipKind, SelectableChip, TypeChipEntry,
};
use crate::app::Msg;
use crate::domain::prefs::{ClickMode, ClickModePrefs};
use crate::domain::selection::{TagSelection, TypeSelection};
use crate::kit::dnd::{self, Payload, Zone};
use crate::kit::{set_class, UiShell};
use crate::query_bar::{QueryChipStates, QueryFunc};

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

pub(super) struct ModeControllerInit {
    pub(super) shell: UiShell,
    pub(super) finder: Finder,
    pub(super) query_chips: Rc<RefCell<QueryChipStates>>,
    pub(super) tag_sel: Rc<RefCell<TagSelection>>,
    pub(super) type_sel: Rc<RefCell<TypeSelection>>,
    pub(super) tag_last_emitted: Rc<RefCell<Vec<ttfm::TypedTag>>>,
    pub(super) type_last_emitted: Rc<RefCell<Vec<ttfm::TagType>>>,
    pub(super) tag_chips: Rc<RefCell<Vec<ChipEntry>>>,
    pub(super) type_chips: Rc<RefCell<Vec<TypeChipEntry>>>,
}

pub(super) struct ModeInner {
    pub(super) state: RefCell<SideModeState>,
    last_view_mode: Cell<SideViewMode>,
    pub(super) type_toggle: gtk::Button,
    pub(super) click_button: gtk::Button,
    pub(super) func_button: gtk::Button,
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
    pub(super) shell: UiShell,
}

#[derive(Clone)]
pub(super) struct SideModeController {
    pub(super) inner: Rc<ModeInner>,
}

#[derive(Clone)]
pub(super) struct WeakSideModeController(Weak<ModeInner>);

impl WeakSideModeController {
    pub(super) fn upgrade(&self) -> Option<SideModeController> {
        self.0.upgrade().map(|inner| SideModeController { inner })
    }
}

pub(super) fn with_modes(
    weak: &Weak<ModeInner>,
    f: impl FnOnce(&SideModeController),
) {
    if let Some(inner) = weak.upgrade() {
        f(&SideModeController { inner });
    }
}

impl SideModeController {
    pub(super) fn downgrade(&self) -> WeakSideModeController {
        WeakSideModeController(Rc::downgrade(&self.inner))
    }

    pub(super) fn new(init: ModeControllerInit) -> Self {
        let type_toggle = build_type_toggle_button(&init.shell);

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
                last_view_mode: Cell::new(SideViewMode::Grouped),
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
                shell: init.shell,
            }),
        };
        ctrl.sync_click_visual();
        ctrl.sync_clear();
        ctrl.wire_controls();
        wire_type_toggle_scissors(
            &ctrl.inner.type_toggle,
            Rc::downgrade(&ctrl.inner),
        );
        ctrl
    }

    pub(super) fn type_toggle(&self) -> &gtk::Button {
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

    pub(super) fn view_mode(&self) -> SideViewMode {
        self.inner.state.borrow().effective_view_mode()
    }

    /// Return whether the right pane is currently in Types-only mode.
    pub(super) fn is_type_mode(&self) -> bool {
        self.view_mode() == SideViewMode::Types
    }

    pub(super) fn is_grouped_mode(&self) -> bool {
        self.view_mode() == SideViewMode::Grouped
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
        let desired = self.inner.state.borrow().effective_view_mode();
        sync_type_toggle_visual(&self.inner.type_toggle, desired);
        if self.inner.last_view_mode.replace(desired) != desired {
            if self.is_focused() {
                self.clear_focus_selections_and_notify();
            }
            self.inner.shell.tx.emit(Msg::Refresh);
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
        sel: &crate::domain::selection::ChipSelection<K>,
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
            self.inner
                .shell
                .tx
                .emit(Msg::TagSelectionChanged(Vec::new()));
        }
        if !self.inner.type_last_emitted.borrow().is_empty() {
            self.inner.type_last_emitted.borrow_mut().clear();
            self.inner
                .shell
                .tx
                .emit(Msg::TypeSelectionChanged(Vec::new()));
        }
    }

    pub(super) fn apply_manual_view_mode(&self, mode: SideViewMode) {
        let effect = self.inner.state.borrow_mut().set_view_mode_manual(mode);
        self.finish_view_mode_change(effect);
    }

    fn finish_view_mode_change(
        &self,
        effect: super::mode_model::TypeToggleEffect,
    ) {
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
        let next = self.inner.state.borrow().effective_view_mode();
        sync_type_toggle_visual(&self.inner.type_toggle, next);
        let changed = self.inner.last_view_mode.replace(next) != next;
        if changed && self.is_focused() {
            self.clear_focus_selections_and_notify();
        }
        if changed || effect.type_changed {
            self.inner.shell.tx.emit(Msg::Refresh);
        }
    }

    fn on_type_cycle_clicked(&self) {
        let effect = self.inner.state.borrow_mut().cycle_view_mode();
        self.finish_view_mode_change(effect);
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
        self.inner.shell.tx.emit(Msg::ClearSideQuery);
    }

    fn wire_controls(&self) {
        self.wire_func_button();
        self.wire_random_button();
        self.wire_click_button();

        let weak_t = Rc::downgrade(&self.inner);
        self.inner.type_toggle.connect_clicked(move |_| {
            with_modes(&weak_t, |m| m.on_type_cycle_clicked());
        });
        let right_mode = gtk::GestureClick::new();
        right_mode.set_button(gdk::BUTTON_SECONDARY);
        let weak_menu = Rc::downgrade(&self.inner);
        right_mode.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            with_modes(&weak_menu, |m| m.open_view_mode_menu());
        });
        self.inner.type_toggle.add_controller(right_mode);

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
        dnd::drop_target(btn, &self.inner.shell.tx, move || {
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
                m.inner.state.borrow_mut().roll_random();
                sync_random_button_visual(&m.inner.random_button, true);
                m.inner.shell.tx.emit(Msg::Refresh);
            });
        });

        let right = gtk::GestureClick::new();
        right.set_button(gdk::BUTTON_SECONDARY);
        let weak_clear = Rc::downgrade(&self.inner);
        right.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            with_modes(&weak_clear, |m| {
                if m.is_preview_readonly() {
                    return;
                }
                if m.inner.state.borrow_mut().clear_random() {
                    sync_random_button_visual(&m.inner.random_button, false);
                    m.inner.shell.tx.emit(Msg::Refresh);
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
}
