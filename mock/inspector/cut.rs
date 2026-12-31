use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use super::mode_model::{cut_type_label, cut_type_tooltip, ClickMods};
use super::modes::SideModeController;
use super::selection::ChipKind;
use crate::app::Msg;
use crate::kit::dnd::{self, Origin, Payload, Zone};
use crate::kit::tag_shape::{wrap_in_func_bracket, TagShape, TagShapeKind};
use crate::kit::{context_menu, style, UiShell};
use crate::query_bar::{block_has_parts, part_text, BlockPart, QueryFunc};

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

fn split_func_operand(expr: &str) -> Option<(QueryFunc, &str)> {
    let trimmed = expr.trim();
    for func in QueryFunc::ALL {
        let Some(open) = func.open_token() else {
            continue;
        };
        if let Some(rest) = trimmed.strip_prefix(open) {
            if let Some(inner) = rest.strip_suffix(')') {
                return Some((func, inner));
            }
        }
    }
    None
}

fn operand_inner_shape(expr: &str) -> TagShape {
    let pal = style::tag_palette();
    let trimmed = expr.trim();
    if let Some(ty_name) = trimmed.strip_suffix(':') {
        let sh = TagShape::type_text(26.0, ty_name, pal.outline_default());
        sh.add_css_class("tag-shape-md");
        return sh;
    }
    if block_has_parts(trimmed) {
        let sh = TagShape::tag_text(
            26.0,
            part_text(trimmed, BlockPart::Type),
            part_text(trimmed, BlockPart::Label),
            pal.outline_default(),
        );
        sh.add_css_class("tag-shape-md");
        return sh;
    }
    let sh = TagShape::label_text(26.0, trimmed, pal.outline_default());
    sh.add_css_class("tag-shape-md");
    sh
}

fn cut_operand_widget(
    id: u64,
    expr: &str,
    shell: &UiShell,
    modes: &SideModeController,
) -> gtk::Widget {
    let widget: gtk::Widget =
        if let Some((func, inner)) = split_func_operand(expr) {
            let pal = style::tag_palette();
            let shape = operand_inner_shape(inner);
            let box_w = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            box_w.add_css_class("tag-chip");
            box_w.add_css_class("tag-shape-host");
            if func == QueryFunc::Paren {
                box_w.append(&wrap_in_func_bracket(
                    "()",
                    func.menu_label(),
                    pal.nest_purple,
                    &shape,
                ));
            } else {
                box_w.append(&wrap_in_func_bracket(
                    func.button_label(),
                    func.menu_label(),
                    pal.calm_teal,
                    &shape,
                ));
            }
            box_w.set_tooltip_text(Some(expr));
            box_w.upcast()
        } else {
            let box_w = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            box_w.add_css_class("tag-chip");
            box_w.add_css_class("tag-shape-host");
            box_w.append(&operand_inner_shape(expr));
            box_w.set_tooltip_text(Some(expr));
            box_w.upcast()
        };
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
    let pal = style::tag_palette();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("tag-shape-host");
    row.add_css_class(if types.len() > 1 {
        "stack-chip"
    } else {
        "tag-chip"
    });
    let shape = TagShape::new(TagShapeKind::Type, 26.0);
    shape.add_css_class("tag-shape-md");
    shape.set_style(pal.outline_default());
    let cut_icon = gtk::Image::from_icon_name("edit-cut-symbolic");
    cut_icon.set_pixel_size(11);
    shape.set_head_child(Some(&cut_icon));
    let display = match types {
        [one] => one.to_string(),
        [first, rest @ ..] => format!("{first} (+{})", rest.len()),
        [] => String::new(),
    };
    let lbl = gtk::Label::new(Some(&display));
    lbl.add_css_class("tag-shape-type");
    lbl.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    lbl.set_max_width_chars(26);
    shape.set_single_child(Some(&lbl));
    if types.len() > 1 {
        shape.set_stack_layers(3);
    }
    row.append(&shape);
    row.set_tooltip_text(Some(&tooltip));
    let widget: gtk::Widget = row.upcast();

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
