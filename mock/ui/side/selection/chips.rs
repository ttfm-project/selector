use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::TypedTag;

use super::super::super::dnd::{self, Origin, Payload};
use super::super::super::identicon::CompactTagChip;
use super::TagSelectionController;
use crate::app::Msg;
use crate::model::query::QueryFunc;
use crate::model::side_mode::{resolve_drag_origin, ClickMods};
use crate::model::tags::{format_tag_display, tag_text};

pub(in crate::ui::side) struct TagChipSpec<'a> {
    pub(in crate::ui::side) prefix: Option<&'a str>,
    pub(in crate::ui::side) label_text: &'a str,
    pub(in crate::ui::side) suffix: Option<&'a str>,
    pub(in crate::ui::side) full_display: &'a str,
    pub(in crate::ui::side) tooltip: &'a str,
    pub(in crate::ui::side) base_class: &'static str,
    pub(in crate::ui::side) tag: &'a TypedTag,
    pub(in crate::ui::side) origin: Origin,
}

pub(in crate::ui::side) fn selectable_tag_chip(
    spec: TagChipSpec<'_>,
    ctrl: &Rc<TagSelectionController>,
    attached_keys: &Rc<RefCell<Vec<TypedTag>>>,
) -> CompactTagChip {
    let chip = CompactTagChip::new(
        spec.prefix,
        spec.label_text,
        spec.suffix,
        spec.full_display,
        spec.tooltip,
        spec.base_class,
    );
    let root = &chip.root;

    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
    let (captured, sel_press, tag_press, tx_press, modes_press, root_press) = (
        mods.clone(),
        Rc::downgrade(&ctrl.selection),
        spec.tag.clone(),
        ctrl.ctx.tx.clone(),
        ctrl.modes.downgrade(),
        root.downgrade(),
    );
    click.connect_pressed(move |gesture, _, _, _| {
        if root_press
            .upgrade()
            .is_some_and(|w| w.has_css_class("tag-chip-editing"))
        {
            return;
        }
        captured.set(gesture.current_event_state());
        let (Some(modes_p), Some(sel_p)) =
            (modes_press.upgrade(), sel_press.upgrade())
        else {
            return;
        };
        if modes_p.is_preview_readonly() {
            return;
        }
        let targets = sel_p.borrow().drag_targets(&tag_press);
        tx_press.emit(Msg::StageTempTags(targets));
    });
    let (ctrl_c, tag_c, root_rel) =
        (Rc::downgrade(ctrl), spec.tag.clone(), root.downgrade());
    click.connect_released(move |_, _, _, _| {
        if root_rel
            .upgrade()
            .is_some_and(|w| w.has_css_class("tag-chip-editing"))
        {
            return;
        }
        if let Some(ctrl_c) = ctrl_c.upgrade() {
            ctrl_c.handle_chip_click(
                tag_c.clone(),
                ClickMods::from_state(mods.get()),
            );
        }
    });
    root.add_controller(click);

    let (
        sel_drag,
        attached_drag,
        tag_drag,
        text_drag,
        modes_drag,
        origin,
        root_drag,
    ) = (
        Rc::downgrade(&ctrl.selection),
        Rc::downgrade(attached_keys),
        spec.tag.clone(),
        format_tag_display(spec.tag),
        ctrl.modes.downgrade(),
        spec.origin,
        root.downgrade(),
    );
    dnd::drag_source(root, move |_| {
        if root_drag
            .upgrade()
            .is_some_and(|w| w.has_css_class("tag-chip-editing"))
        {
            return None;
        }
        let (Some(sel_d), Some(attached_d), Some(modes_d)) = (
            sel_drag.upgrade(),
            attached_drag.upgrade(),
            modes_drag.upgrade(),
        ) else {
            return None;
        };
        let targets = sel_d.borrow().drag_targets(&tag_drag);
        let func = modes_d.effective_func();
        if func != QueryFunc::Id {
            let joined =
                targets.iter().map(tag_text).collect::<Vec<_>>().join(" | ");
            let expr = func.apply(&joined);
            let badge = func.display_chip(&joined);
            return Some((badge, dnd::provider(Payload::Operand(expr), &[])));
        }
        let eff_origin =
            resolve_drag_origin(&targets, &attached_d.borrow(), origin);
        let (badge, payload) = match targets.as_slice() {
            [one] => (text_drag.clone(), Payload::Tag(one.clone(), eff_origin)),
            many => (
                format!("{} 件のタグ", many.len()),
                Payload::Tags(many.to_vec(), eff_origin),
            ),
        };
        Some((badge, dnd::provider(payload, &[])))
    });
    chip
}
