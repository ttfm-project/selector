use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::Item;

use super::model::{focus_actions_for, FocusAction};
use super::open_apps::{
    resolve_open_app, split_button_icon, split_button_label,
};
use super::preview::Editability;
use super::FocusOverlay;
use crate::app::Msg;
use crate::kit::{arrow_down_icon, arrow_up_icon, Tx};

#[derive(Clone, Copy)]
enum ActionIcon {
    Theme(&'static str),
    ArrowUp,
    ArrowDown,
}

impl ActionIcon {
    fn build(self, size: i32) -> gtk::Image {
        match self {
            Self::Theme(name) => {
                let img = gtk::Image::from_icon_name(name);
                img.set_pixel_size(size);
                img
            }
            Self::ArrowUp => arrow_up_icon(size),
            Self::ArrowDown => arrow_down_icon(size),
        }
    }
}

#[derive(Clone, Copy)]
enum HotkeyCap {
    Text(&'static str),
    Return,
}

fn build_action_button_parts(
    icon: gtk::Image,
    label: &str,
    tx: &Tx,
    msg: Msg,
) -> (gtk::Button, gtk::Image, gtk::Label) {
    let btn = gtk::Button::new();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_halign(gtk::Align::Center);
    row.set_valign(gtk::Align::Center);
    let text = gtk::Label::new(Some(label));
    row.append(&icon);
    row.append(&text);
    btn.set_child(Some(&row));
    let tx = tx.clone();
    btn.connect_clicked(move |_| tx.emit(msg.clone()));
    (btn, icon, text)
}

fn build_action_button(
    action_icon: ActionIcon,
    label: &str,
    tx: &Tx,
    msg: Msg,
) -> gtk::Button {
    build_action_button_parts(action_icon.build(15), label, tx, msg).0
}

pub(super) fn action_button_parts(
    icon_name: &str,
    label: &str,
    tx: &Tx,
    msg: Msg,
) -> (gtk::Button, gtk::Image, gtk::Label) {
    let icon = gtk::Image::from_icon_name(icon_name);
    icon.set_pixel_size(15);
    build_action_button_parts(icon, label, tx, msg)
}

pub(super) fn action_button_with_icon(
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
pub(crate) fn select_overflow_indices(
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
    icon: ActionIcon,
    label: &'static str,
    msg: Msg,
    priority: u8,
}

fn build_more_menu_item(
    action_icon: ActionIcon,
    label: &str,
    hotkey_hint: Option<&str>,
    name: Option<&str>,
    panel: &crate::kit::overlay::Panel,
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
    let icon = action_icon.build(15);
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

impl FocusOverlay {
    pub(super) fn build_actions_row(
        &self,
        focused: &[Item],
        stage_pin: Option<bool>,
        preview: bool,
        editing: bool,
        editability: &Editability,
        available_width: i32,
    ) -> gtk::Box {
        let tx = &self.shell.tx;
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
                    let b = build_action_button(
                        ActionIcon::ArrowUp,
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
                        icon: ActionIcon::ArrowUp,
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
                        icon: ActionIcon::Theme("list-add-symbolic"),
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
                        icon: ActionIcon::Theme("text-x-generic-symbolic"),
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
                        icon: ActionIcon::Theme("text-editor-symbolic"),
                        label: "書込",
                        msg: Msg::SaveInlineEdit,
                        priority: 4,
                    });
                }
                FocusAction::OpenExternal => {
                    let can_edit = *editability == Editability::Editable;
                    let (icon, label) = match focused {
                        [only] => {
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
                            self.build_open_split_button(focused, can_edit),
                            &[HotkeyCap::Return],
                        ),
                        icon: ActionIcon::Theme(icon),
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
                (
                    ActionIcon::Theme("edit-undo-symbolic"),
                    "解除",
                    "一時配置へ戻す (P)",
                )
            } else {
                (ActionIcon::ArrowDown, "仮留", "下ペインの仮置きへ固定 (P)")
            };
            let pin = build_action_button(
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
            let panel = self.shell.panel.clone();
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
                        *icon,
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
                        ActionIcon::Theme("user-trash-symbolic"),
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
}
