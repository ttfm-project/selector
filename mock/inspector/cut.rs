use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use super::mode_model::{cut_type_label, cut_type_tooltip, ClickMods};
use super::modes::SideModeController;
use super::selection::{tag_chip_label, ChipKind};
use crate::app::Msg;
use crate::kit::dnd::{self, Origin, Payload, Zone};
use crate::kit::{context_menu, stack_icon_widget, UiShell};
use crate::query_bar::QueryFunc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CutKind {
    Types(Vec<TagType>),
    Operand(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CutEntry {
    pub(super) id: u64,
    pub(super) kind: CutKind,
}

pub(super) fn build_cut_chip(
    entry: &CutEntry,
    shell: &UiShell,
    modes: &SideModeController,
) -> gtk::Widget {
    let id = entry.id;
    match &entry.kind {
        CutKind::Types(types) => cut_types_widget(id, types, shell, modes),
        CutKind::Operand(expr) => cut_operand_widget(id, expr, shell, modes),
    }
}

fn cut_operand_widget(
    id: u64,
    expr: &str,
    shell: &UiShell,
    modes: &SideModeController,
) -> gtk::Widget {
    let widget: gtk::Widget = tag_chip_label(expr, "tag-chip").upcast();
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
    let cap = mods.clone();
    click.connect_pressed(move |gesture, _, _, _| {
        cap.set(gesture.current_event_state());
    });
    let (modes_rel, tx_rel, expr_rel) =
        (modes.clone(), shell.tx.clone(), expr.to_string());
    click.connect_released(move |_, _, _, _| {
        if modes_rel.is_focused() || modes_rel.is_preview_readonly() {
            return;
        }
        let mode =
            modes_rel.effective_click_mode(ClickMods::from_state(mods.get()));
        tx_rel.emit(Msg::ApplyFuncQuery {
            mode,
            operands: vec![expr_rel.clone()],
        });
        tx_rel.emit(Msg::RemoveCutType(id));
    });
    widget.add_controller(click);

    let modes_menu = modes.clone();
    context_menu(&widget, shell, move |panel, tx| {
        if modes_menu.is_preview_readonly() {
            return None;
        }
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        menu.append(&panel.button("枠から消す", tx, Msg::RemoveCutType(id)));
        Some(menu)
    });
    dnd::chip_source(&widget, Payload::CutOperand(expr.to_string(), id), expr);
    widget
}

fn cut_types_widget(
    id: u64,
    types: &[TagType],
    shell: &UiShell,
    modes: &SideModeController,
) -> gtk::Widget {
    let text = cut_type_label(types);
    let tooltip = cut_type_tooltip(types);
    let payload = match types {
        [one] => Payload::Type(one.clone(), Origin::CutType(id)),
        many => Payload::Types(many.to_vec(), Origin::CutType(id)),
    };
    let widget: gtk::Widget = if types.len() > 1 {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        row.add_css_class("stack-chip");
        row.append(&stack_icon_widget(18));
        let label = gtk::Label::new(Some(&text));
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(26);
        row.append(&label);
        row.set_tooltip_text(Some(&tooltip));
        row.upcast()
    } else {
        tag_chip_label(&text, "tag-chip").upcast()
    };

    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
    let (cap, tx_p, ts_p, modes_p) = (
        mods.clone(),
        shell.tx.clone(),
        types.to_vec(),
        modes.clone(),
    );
    click.connect_pressed(move |gesture, _, _, _| {
        cap.set(gesture.current_event_state());
        if modes_p.is_preview_readonly() {
            return;
        }
        tx_p.emit(Msg::StageTempTypes(ts_p.clone()));
    });
    let (modes_rel, tx_rel, ts_rel) =
        (modes.clone(), shell.tx.clone(), types.to_vec());
    click.connect_released(move |_, _, _, _| {
        if modes_rel.is_focused()
            || modes_rel.is_preview_readonly()
            || ts_rel.is_empty()
        {
            return;
        }
        let mode =
            modes_rel.effective_click_mode(ClickMods::from_state(mods.get()));
        let func = modes_rel.current_func();
        if func != QueryFunc::Id {
            let operands = ts_rel
                .iter()
                .map(|t| func.apply(&format!("{t}:")))
                .collect();
            tx_rel.emit(Msg::ApplyFuncQuery { mode, operands });
            modes_rel.consume_func_oneshot();
            tx_rel.emit(Msg::RemoveCutType(id));
            return;
        }
        tx_rel.emit(TagType::msg_apply(mode, ts_rel.clone()));
        tx_rel.emit(Msg::RemoveCutType(id));
    });
    widget.add_controller(click);

    let (menu_payload, modes_menu) = (payload.clone(), modes.clone());
    context_menu(&widget, shell, move |panel, tx| {
        if modes_menu.is_preview_readonly() {
            return None;
        }
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        menu.append(&panel.button(
            "下ペインへ仮置き",
            tx,
            Msg::Dropped(menu_payload.clone(), Zone::Stage),
        ));
        menu.append(&panel.button("枠から消す", tx, Msg::RemoveCutType(id)));
        Some(menu)
    });

    dnd::chip_source(&widget, payload, &text);
    widget
}
