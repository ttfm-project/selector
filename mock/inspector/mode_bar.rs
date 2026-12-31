use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::mode_model::{
    click_mode_key, click_mode_menu_label, click_mode_visual, func_key,
    type_chip_text, SideModeState, SideViewMode,
};
use super::modes::{with_modes, ModeInner, SideModeController};
use super::selection::{ChipEntry, TypeChipEntry};
use crate::app::Msg;
use crate::domain::prefs::ClickMode;
use crate::kit::dnd::{self, Zone};
use crate::kit::{
    func_icon, func_menu_content, replace_arrow_icon, resource_icon_image,
    set_class, UiShell,
};
use crate::query_bar::QueryFunc;

fn view_mode_stack_child(mode: SideViewMode) -> &'static str {
    match mode {
        SideViewMode::Grouped => "grouped",
        SideViewMode::Types => "types",
        SideViewMode::Tags => "tags",
    }
}

pub(super) fn sync_type_toggle_visual(btn: &gtk::Button, mode: SideViewMode) {
    set_class(btn, "side-type-active", mode == SideViewMode::Types);
    set_class(btn, "side-tags-active", mode == SideViewMode::Tags);
    let tip = format!(
        "表示: {} (左クリックで切替 / 右クリックで一覧 / ドラッグ中にドロップで Type 切り取り)",
        mode.menu_label()
    );
    btn.set_tooltip_text(Some(&tip));
    if btn.has_css_class("side-type-scissors") {
        return;
    }
    if let Some(stack) = btn.child().and_downcast::<gtk::Stack>() {
        stack.set_visible_child_name(view_mode_stack_child(mode));
    }
}

pub(super) fn build_type_toggle_button(shell: &UiShell) -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_widget_name("side-type-toggle");
    btn.add_css_class("side-type-toggle");
    btn.add_css_class("flat");
    btn.set_valign(gtk::Align::Center);

    let stack = gtk::Stack::new();
    stack.set_hhomogeneous(true);
    stack.set_vhomogeneous(true);
    stack.set_transition_type(gtk::StackTransitionType::None);

    let icon_grouped = resource_icon_image(
        "typedtag-type-outline-symbolic.svg",
        "type-toggle-icon-grouped",
        22,
    );
    stack.add_named(&icon_grouped, Some("grouped"));

    let icon_types = resource_icon_image(
        "typedtag-type-symbolic.svg",
        "type-toggle-icon-types",
        22,
    );
    stack.add_named(&icon_types, Some("types"));

    let icon_tags = resource_icon_image(
        "typedtag-symbolic.svg",
        "type-toggle-icon-tags",
        22,
    );
    stack.add_named(&icon_tags, Some("tags"));

    let scissors = gtk::Image::from_icon_name("edit-cut-symbolic");
    scissors.set_widget_name("type-toggle-scissors");
    scissors.set_pixel_size(14);
    stack.add_named(&scissors, Some("scissors"));
    stack.set_visible_child_name("grouped");
    btn.set_child(Some(&stack));

    dnd::drop_target(&btn, &shell.tx, || Zone::SideTypeTab);
    sync_type_toggle_visual(&btn, SideViewMode::Grouped);
    btn
}

pub(super) fn wire_type_toggle_scissors(
    btn: &gtk::Button,
    weak_inner: std::rc::Weak<ModeInner>,
) {
    let Some(stack) = btn.child().and_downcast::<gtk::Stack>() else {
        return;
    };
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
        } else {
            let mode =
                weak_inner.upgrade().map_or(SideViewMode::Grouped, |m| {
                    m.state.borrow().effective_view_mode()
                });
            view_mode_stack_child(mode)
        };
        s.set_visible_child_name(child);
        set_class(&b, "side-type-scissors", cut);
        true
    });
}

pub(super) fn sync_click_button_visual(
    button: &gtk::Button,
    state: &SideModeState,
) {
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

pub(super) fn sync_func_button_visual(button: &gtk::Button, func: QueryFunc) {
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

pub(super) fn sync_func_chip_labels(
    func: QueryFunc,
    tag_chips: &[ChipEntry],
    type_chips: &[TypeChipEntry],
) {
    for entry in tag_chips {
        let display = func.display_chip(&entry.base_display);
        let tip = func.display_chip(&entry.base_tooltip);
        entry.compact.set_display(&display, &tip);
        entry.compact.set_func_wrapper(func);
    }
    for entry in type_chips {
        let base = type_chip_text(&entry.tag_type);
        let display = func.display_chip(&base);
        entry.label.set_label(entry.tag_type.as_str());
        entry.set_func_wrapper(func);
        entry.widget.set_tooltip_text(Some(&display));
    }
}

pub(super) fn build_func_button_widget() -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_widget_name("side-func-mode");
    btn.add_css_class("flat");
    btn.add_css_class("side-func-mode");
    btn.set_valign(gtk::Align::Center);
    sync_func_button_visual(&btn, QueryFunc::Id);
    btn
}

pub(super) fn sync_random_button_visual(button: &gtk::Button, active: bool) {
    set_class(button, "random-mode-active", active);
    let tip = if active {
        "ランダム表示: ON (左クリックで再シャッフル / 右クリックで通常順へ)"
    } else {
        "ランダム表示: OFF (左クリックでランダム化)"
    };
    button.set_tooltip_text(Some(tip));
}

pub(super) fn build_random_button_widget() -> gtk::Button {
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
    checks: &[(ClickMode, glib::WeakRef<gtk::CheckButton>)],
    cycle: &[ClickMode],
) {
    let lock_last = cycle.len() <= 1;
    for (mode, cb) in checks {
        if let Some(cb) = cb.upgrade() {
            let only_one = lock_last && cycle.contains(mode);
            cb.set_sensitive(!only_one);
        }
    }
}

impl SideModeController {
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
            let (weak_n, p_n) = (
                Rc::downgrade(&self.inner),
                self.inner.shell.panel.downgrade(),
            );
            name_btn.connect_clicked(move |_| {
                with_modes(&weak_n, |m| m.set_click_base(mode));
                if let Some(p_n) = p_n.upgrade() {
                    p_n.close();
                }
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
                        m.inner.shell.tx.emit(Msg::UpdateClickModePrefs(next));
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
                        m.inner.shell.tx.emit(Msg::UpdateClickModePrefs(next));
                    }
                });
            });

            grid.attach(&cycle_cb, 0, row, 1, 1);
            grid.attach(&ctrl_rb, 1, row, 1, 1);
            grid.attach(&alt_rb, 2, row, 1, 1);
            grid.attach(&name_btn, 3, row, 1, 1);
        }

        let weak_checks: Vec<(ClickMode, glib::WeakRef<gtk::CheckButton>)> =
            checks_vec
                .iter()
                .map(|(mode, cb)| (*mode, cb.downgrade()))
                .collect();
        sync_cycle_checkbox_sensitivity(&weak_checks, &prefs_now.cycle);
        for (mode, cb) in &checks_vec {
            let mode = *mode;
            let weak_cm = Rc::downgrade(&self.inner);
            let all_checks = weak_checks.clone();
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
                    m.inner
                        .shell
                        .tx
                        .emit(Msg::UpdateClickModePrefs(normalized));
                });
            });
        }

        let anchor = &self.inner.click_button;
        self.inner.shell.panel.open(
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
                (Rc::downgrade(&self.inner), self.inner.shell.panel.clone());
            item.connect_clicked(move |_| {
                with_modes(&weak_fm, |m| m.set_func(func));
                panel.close();
            });
            menu.append(&item);
        }
        let anchor = &self.inner.func_button;
        self.inner.shell.panel.open(
            anchor,
            0.0,
            f64::from(anchor.height()),
            &menu,
        );
    }

    pub(super) fn open_view_mode_menu(&self) {
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        menu.set_widget_name("view-mode-menu");
        let current = self.view_mode();
        for mode in SideViewMode::ALL {
            let item = gtk::Button::with_label(mode.menu_label());
            let key = view_mode_stack_child(mode);
            item.set_widget_name(&format!("view-mode-item-{key}"));
            item.add_css_class("flat");
            item.set_halign(gtk::Align::Fill);
            if mode == current {
                item.add_css_class("tag-chip-selected");
            }
            let (weak_vm, panel) =
                (Rc::downgrade(&self.inner), self.inner.shell.panel.clone());
            item.connect_clicked(move |_| {
                with_modes(&weak_vm, |m| m.apply_manual_view_mode(mode));
                panel.close();
            });
            menu.append(&item);
        }
        let anchor = &self.inner.type_toggle;
        self.inner.shell.panel.open(
            anchor,
            0.0,
            f64::from(anchor.height()),
            &menu,
        );
    }
}
