//! Stage chip GTK builder (zero DB dependency).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::shelf::{stage_temp_rank_class, StageEntry, Staged};
use crate::app::Msg;
use crate::domain::identicon::{
    is_always_icon_label, parse_origin_id_label, CompactSlot,
};
use crate::focus::model::{
    format_tags_for_clipboard, tags_definition_query, types_definition_query,
};
use crate::kit::dnd::{self, Zone};
use crate::kit::identicon::{label_identicon_widget, origin_id_widget};
use crate::kit::{context_menu, on_click, stack_icon_widget, Tx, UiShell};

const STAGE_FLASH_SINGLE_MS: u64 = 900;
const STAGE_FLASH_STACK_STEPS_MS: &[u64] = &[350, 180, 350, 180, 900];

fn run_stack_flash_step(weak: glib::WeakRef<gtk::Button>, step: usize) {
    let Some(delay) = STAGE_FLASH_STACK_STEPS_MS.get(step).copied() else {
        return;
    };
    glib::timeout_add_local_once(Duration::from_millis(delay), move || {
        let Some(btn) = weak.upgrade() else {
            return;
        };
        if btn.parent().is_none() {
            return;
        }
        match step {
            0 | 2 => {
                btn.remove_css_class("stage-rank-boost");
                btn.remove_css_class("stage-rank-boost-stack");
                run_stack_flash_step(weak, step + 1);
            }
            1 | 3 => {
                btn.add_css_class("stage-rank-boost");
                btn.add_css_class("stage-rank-boost-stack");
                run_stack_flash_step(weak, step + 1);
            }
            _ => {
                btn.remove_css_class("stage-boost-pulsing");
                btn.remove_css_class("stage-rank-boost");
                btn.remove_css_class("stage-rank-boost-stack");
            }
        }
    });
}

fn schedule_stage_boost_flash(btn: &gtk::Button, is_stack: bool) {
    btn.add_css_class("stage-rank-boost");
    if !is_stack {
        let weak = btn.downgrade();
        glib::timeout_add_local_once(
            Duration::from_millis(STAGE_FLASH_SINGLE_MS),
            move || {
                if let Some(btn) = weak.upgrade() {
                    btn.remove_css_class("stage-rank-boost");
                }
            },
        );
        return;
    }
    btn.add_css_class("stage-rank-boost-stack");
    btn.add_css_class("stage-boost-pulsing");
    run_stack_flash_step(btn.downgrade(), 0);
}

struct ChipLabels {
    full_widget: gtk::Widget,
    compact_box: Option<gtk::Box>,
    label_chars: usize,
    always_compact: bool,
}

fn build_chip_labels(staged: &Staged, full_text: &str) -> ChipLabels {
    let compact_parts = staged.compact_parts();
    let origin_id = compact_parts.as_ref().and_then(|(p, lbl, sfx)| {
        let prefix = p.as_deref()?;
        let (origin, offset) = parse_origin_id_label(prefix, lbl)?;
        Some((prefix, origin, offset, sfx.as_deref()))
    });
    let full_widget: gtk::Widget =
        if let Some((prefix, origin, offset, sfx)) = origin_id {
            let fbox = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            fbox.set_valign(gtk::Align::Center);
            fbox.append(&gtk::Label::new(Some(prefix)));
            fbox.append(&origin_id_widget(origin, offset));
            if let Some(sfx) = sfx {
                fbox.append(&gtk::Label::new(Some(sfx)));
            }
            fbox.upcast()
        } else {
            gtk::Label::new(Some(full_text)).upcast()
        };
    let mut label_chars = 0usize;
    let mut always_compact = false;
    let compact_box = compact_parts.map(|(prefix, lbl_text, suffix)| {
        label_chars = lbl_text.chars().count();
        always_compact = prefix
            .as_deref()
            .is_some_and(|p| is_always_icon_label(p, &lbl_text));
        let cbox = gtk::Box::new(gtk::Orientation::Horizontal, 3);
        cbox.set_valign(gtk::Align::Center);
        if let Some(prefix) = &prefix {
            cbox.append(&gtk::Label::new(Some(prefix)));
        }
        cbox.append(&label_identicon_widget(&lbl_text));
        if let Some(suffix) = &suffix {
            cbox.append(&gtk::Label::new(Some(suffix)));
        }
        cbox.set_visible(false);
        cbox
    });
    ChipLabels {
        full_widget,
        compact_box,
        label_chars,
        always_compact,
    }
}

fn wire_chip_click(placed: &gtk::Button, entry: &StageEntry, tx: &Tx) {
    let is_items = matches!(entry.staged, Staged::Items(_));
    let shift_held = Rc::new(Cell::new(false));
    if is_items {
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let sh_p = shift_held.clone();
        click.connect_pressed(move |g, _, _, _| {
            sh_p.set(
                g.current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK),
            );
        });
        let sh_r = shift_held.clone();
        click.connect_released(move |g, _, _, _| {
            if g.current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK)
            {
                sh_r.set(true);
            }
        });
        placed.add_controller(click);
    }
    let (tx_click, click_id) = (tx.clone(), entry.id);
    placed.connect_clicked(move |_| {
        if is_items && shift_held.take() {
            tx_click.emit(Msg::StageAddToSelection(click_id));
        } else {
            tx_click.emit(Msg::StagedClicked(click_id));
        }
    });
}

fn wire_item_drop_target(placed: &gtk::Button, entry: &StageEntry, tx: &Tx) {
    let Staged::Items(items) = &entry.staged else {
        return;
    };
    let entry_id = entry.id;
    let target_ids: Vec<_> = items.iter().map(|item| item.id).collect();
    let single_dir_badge = entry.staged.single_dir_drop_badge();
    placed.add_css_class("stage-item-drop-target");
    dnd::drop_target_with_hover(
        placed,
        tx,
        move || Zone::StageItems {
            stage_id: entry_id,
            ids: target_ids.clone(),
        },
        move |entering, _| {
            if !entering {
                dnd::preview_active_badge(None);
                return;
            }
            let is_item_drag = matches!(
                dnd::active_drag().as_ref(),
                Some(dnd::Payload::Items(_) | dnd::Payload::StagedItems(_, _))
            );
            if is_item_drag {
                if let Some(text) = &single_dir_badge {
                    dnd::preview_active_badge(Some(text));
                }
            }
        },
    );
}

fn wire_stage_drag(
    placed: &gtk::Button,
    entry: &StageEntry,
    is_temp: bool,
    full_text: &str,
    payload: &dnd::Payload,
    tx: &Tx,
    dragging: &Rc<Cell<bool>>,
) {
    if !is_temp {
        placed.add_css_class("stage-pinned");
        dnd::chip_source(placed, payload.clone(), full_text);
        return;
    }
    let rank_class = stage_temp_rank_class(entry.rank);
    placed.add_css_class("stage-temp");
    placed.add_css_class(rank_class);
    let (btn_ref, dragging_b, tx_b, id) =
        (placed.downgrade(), dragging.clone(), tx.clone(), entry.id);
    let (dragging_e, tx_e) = (dragging.clone(), tx.clone());
    dnd::stage_drag_source(
        placed,
        payload.clone(),
        full_text,
        move || {
            if let Some(btn_ref) = btn_ref.upgrade() {
                btn_ref.remove_css_class("stage-temp");
                btn_ref.remove_css_class("stage-rank-boost");
                btn_ref.remove_css_class("stage-rank-boost-stack");
                btn_ref.remove_css_class("stage-boost-pulsing");
                btn_ref.remove_css_class(rank_class);
                btn_ref.add_css_class("stage-pinned");
            }
            dragging_b.set(true);
            tx_b.emit(Msg::PromoteStage(id));
        },
        move || {
            dragging_e.set(false);
            tx_e.emit(Msg::Refresh);
        },
    );
}

fn wire_chip_menu(
    placed: &gtk::Button,
    entry: &StageEntry,
    is_temp: bool,
    payload: dnd::Payload,
    shell: &UiShell,
) {
    let entry_id = entry.id;
    let show_as_item = match &entry.staged {
        Staged::Tags(tags) => tags_definition_query(tags),
        Staged::Types(types) => types_definition_query(types),
        Staged::Items(_) => None,
    };
    let copy_text = match &entry.staged {
        Staged::Tags(tags) => format_tags_for_clipboard(tags),
        _ => None,
    };
    context_menu(placed, shell, move |panel, tx| {
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        if is_temp {
            let pin = Msg::ToggleStagePin(entry_id);
            let delete = Msg::Dropped(payload.clone(), Zone::Trash);
            menu.append(&panel.button("固定する", tx, pin));
            menu.append(&panel.button("削除", tx, delete));
        } else {
            let unpin = Msg::ToggleStagePin(entry_id);
            menu.append(&panel.button("固定解除", tx, unpin));
        }
        if let Some(query) = &show_as_item {
            let btn = panel.button(
                "アイテムとして表示",
                tx,
                Msg::SetQuery(query.clone()),
            );
            if !is_temp {
                on_click(&btn, tx, Msg::DemoteStage(entry_id));
            }
            menu.append(&btn);
        }
        if let Some(copy) = &copy_text {
            menu.append(&panel.button(
                "コピー",
                tx,
                Msg::CopyText(copy.clone()),
            ));
        }
        Some(menu)
    });
}

fn measure_compact_slot(
    placed: &gtk::Button,
    labels: &ChipLabels,
) -> CompactSlot {
    let Some(cbox) = &labels.compact_box else {
        let (_, full_width, _, _) =
            placed.measure(gtk::Orientation::Horizontal, -1);
        return CompactSlot {
            full_width,
            compact_width: full_width,
            label_chars: 0,
            compactable: false,
            always_compact: false,
        };
    };
    labels.full_widget.set_visible(true);
    cbox.set_visible(false);
    let (_, full_width, _, _) =
        placed.measure(gtk::Orientation::Horizontal, -1);
    labels.full_widget.set_visible(false);
    cbox.set_visible(true);
    let (_, compact_width, _, _) =
        placed.measure(gtk::Orientation::Horizontal, -1);
    labels.full_widget.set_visible(!labels.always_compact);
    cbox.set_visible(labels.always_compact);
    CompactSlot {
        full_width,
        compact_width,
        label_chars: labels.label_chars,
        compactable: true,
        always_compact: labels.always_compact,
    }
}

pub(super) struct StageChipView {
    pub(super) button: gtk::Button,
    full_widget: gtk::Widget,
    compact_box: Option<gtk::Box>,
    pub(super) slot: CompactSlot,
}

impl StageChipView {
    pub(super) fn set_compacted(&self, compact: bool) {
        let Some(compact_box) = &self.compact_box else {
            return;
        };
        let show_full = !compact;
        if self.full_widget.is_visible() != show_full {
            self.full_widget.set_visible(show_full);
        }
        if compact_box.is_visible() != compact {
            compact_box.set_visible(compact);
        }
    }

    pub(super) fn build(
        entry: &StageEntry,
        is_temp: bool,
        glow: bool,
        shell: &UiShell,
        dragging: &Rc<Cell<bool>>,
    ) -> Self {
        let full_text = entry.staged.text();
        let placed = gtk::Button::new();
        placed.set_tooltip_text(Some(&entry.staged.tooltip()));
        let labels = build_chip_labels(&entry.staged, &full_text);
        let is_stack = entry.staged.is_stack();
        if !is_temp || is_stack || labels.compact_box.is_some() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            if !is_temp {
                let pin = gtk::Image::from_icon_name("view-pin-symbolic");
                pin.set_pixel_size(12);
                pin.add_css_class("stage-pin-icon");
                pin.set_widget_name("stage-pin-icon");
                row.append(&pin);
            }
            if is_stack {
                row.append(&stack_icon_widget(18));
            }
            row.append(&labels.full_widget);
            if let Some(cbox) = &labels.compact_box {
                row.append(cbox);
            }
            placed.set_child(Some(&row));
        } else {
            placed.set_child(Some(&labels.full_widget));
        }
        placed.add_css_class(if is_stack { "stack-chip" } else { "tag-chip" });
        wire_chip_click(&placed, entry, &shell.tx);
        wire_item_drop_target(&placed, entry, &shell.tx);
        if glow {
            schedule_stage_boost_flash(&placed, is_stack);
        }
        let payload = entry.staged.payload(entry.id);
        wire_stage_drag(
            &placed, entry, is_temp, &full_text, &payload, &shell.tx, dragging,
        );
        wire_chip_menu(&placed, entry, is_temp, payload, shell);
        let slot = measure_compact_slot(&placed, &labels);
        Self {
            button: placed,
            full_widget: labels.full_widget,
            compact_box: labels.compact_box,
            slot,
        }
    }
}
