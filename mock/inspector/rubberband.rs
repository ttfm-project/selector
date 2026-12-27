use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::graphene;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::modes::WeakSideModeController;
use super::selection::{
    finish_rubberband_selection, SelectableChip, TagSelectionController,
    TypeSelectionController,
};
use crate::domain::selection::{rects_overlap, Rect};

pub(super) trait RubberbandTarget: Clone + 'static {
    fn selection_is_empty(&self) -> bool;
    fn clear_selection(&self);
    fn is_readonly(&self) -> bool {
        false
    }
    fn begin_drag(&self, ctrl_mod: bool);
    fn update_drag(&self, rect: Rect, overlay: &gtk::Overlay);
    fn finish_drag(&self);
}

#[derive(Clone)]
pub(super) struct SideRubberband {
    pub(super) modes: WeakSideModeController,
    pub(super) tag_base: Rc<RefCell<Vec<TypedTag>>>,
    pub(super) type_base: Rc<RefCell<Vec<TagType>>>,
    pub(super) tag_ctrl: Weak<TagSelectionController>,
    pub(super) type_ctrl: Weak<TypeSelectionController>,
}

impl RubberbandTarget for SideRubberband {
    fn selection_is_empty(&self) -> bool {
        let Some(modes) = self.modes.upgrade() else {
            return true;
        };
        if modes.is_type_mode() {
            self.type_ctrl
                .upgrade()
                .is_none_or(|c| c.selection.borrow().is_empty())
        } else {
            self.tag_ctrl
                .upgrade()
                .is_none_or(|c| c.selection.borrow().is_empty())
        }
    }

    fn is_readonly(&self) -> bool {
        self.modes
            .upgrade()
            .is_some_and(|m| m.is_preview_readonly())
    }

    fn clear_selection(&self) {
        let Some(modes) = self.modes.upgrade() else {
            return;
        };
        if modes.is_type_mode() {
            if let Some(ctrl) = self.type_ctrl.upgrade() {
                ctrl.clear_selection();
            }
        } else if let Some(ctrl) = self.tag_ctrl.upgrade() {
            ctrl.clear_selection();
        }
    }

    fn begin_drag(&self, ctrl_mod: bool) {
        let Some(modes) = self.modes.upgrade() else {
            return;
        };
        if modes.is_type_mode() {
            let base = if ctrl_mod {
                self.type_ctrl
                    .upgrade()
                    .map(|c| c.selection.borrow().items().to_vec())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            *self.type_base.borrow_mut() = base;
        } else {
            let base = if ctrl_mod {
                self.tag_ctrl
                    .upgrade()
                    .map(|c| c.selection.borrow().items().to_vec())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            *self.tag_base.borrow_mut() = base;
        }
    }

    fn update_drag(&self, rect: Rect, overlay: &gtk::Overlay) {
        let Some(modes) = self.modes.upgrade() else {
            return;
        };
        if modes.is_type_mode() {
            let Some(ctrl) = self.type_ctrl.upgrade() else {
                return;
            };
            let hits = drag_hits(&ctrl.chips.borrow(), rect, overlay);
            ctrl.selection
                .borrow_mut()
                .set_from_drag(&self.type_base.borrow(), &hits);
            ctrl.sync_styles();
        } else {
            let Some(ctrl) = self.tag_ctrl.upgrade() else {
                return;
            };
            let hits = drag_hits(&ctrl.chips.borrow(), rect, overlay);
            ctrl.selection
                .borrow_mut()
                .set_from_drag(&self.tag_base.borrow(), &hits);
            ctrl.sync_styles();
        }
    }

    fn finish_drag(&self) {
        let Some(modes) = self.modes.upgrade() else {
            return;
        };
        if modes.is_type_mode() {
            if let Some(ctrl) = self.type_ctrl.upgrade() {
                finish_rubberband_selection(&ctrl, &self.type_base.borrow());
            }
        } else if let Some(ctrl) = self.tag_ctrl.upgrade() {
            finish_rubberband_selection(&ctrl, &self.tag_base.borrow());
        }
    }
}

pub(super) fn widget_rect(
    widget: &gtk::Widget,
    relative_to: &impl IsA<gtk::Widget>,
) -> Option<Rect> {
    if !widget.is_mapped() {
        return None;
    }
    let width = widget.width() as f32;
    let height = widget.height() as f32;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let pt = widget.compute_point(relative_to, &graphene::Point::zero())?;
    Some(Rect {
        left: pt.x(),
        top: pt.y(),
        right: pt.x() + width,
        bottom: pt.y() + height,
    })
}

fn drag_hits<T: Clone, C: SelectableChip<T>>(
    chips: &[C],
    rect: Rect,
    overlay: &gtk::Overlay,
) -> Vec<T> {
    chips
        .iter()
        .filter_map(|entry| {
            let r = widget_rect(entry.widget(), overlay)?;
            rects_overlap(rect, r).then(|| entry.key().clone())
        })
        .collect()
}

pub(super) fn is_interactive_target(
    picked: Option<gtk::Widget>,
    stop_at: &impl IsA<gtk::Widget>,
) -> bool {
    let Some(picked) = picked else {
        return false;
    };
    let orig = picked.clone();
    let stop = stop_at.as_ref();
    let mut cur = Some(picked);
    while let Some(node) = cur {
        let on_chip = node.has_css_class("tag-chip")
            || node.has_css_class("tag-chip-selected")
            || node.has_css_class("tag-chip-forbidden")
            || node.has_css_class("stack-chip")
            || node.is::<gtk::Button>()
            || node.css_name() == "scrollbar";
        if on_chip {
            return true;
        }
        if let Some(expander) = node.downcast_ref::<gtk::Expander>() {
            let in_body = expander
                .child()
                .is_some_and(|c| orig == c || orig.is_ancestor(&c));
            if !in_body {
                return true;
            }
        }
        if node == *stop {
            break;
        }
        cur = node.parent();
    }
    false
}

pub(super) fn attach_rubberband<T: RubberbandTarget>(
    scroller: &gtk::ScrolledWindow,
    target: T,
) -> gtk::Overlay {
    let tab_overlay = gtk::Overlay::new();
    tab_overlay.set_vexpand(true);
    tab_overlay.set_child(Some(scroller));

    let rubberband = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    rubberband.add_css_class("rubberband-box");
    rubberband.set_halign(gtk::Align::Start);
    rubberband.set_valign(gtk::Align::Start);
    rubberband.set_can_target(false);
    rubberband.set_visible(false);
    tab_overlay.add_overlay(&rubberband);

    let just_dragged = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    let (sc_click, target_click, dragged_flag) =
        (scroller.downgrade(), target.clone(), just_dragged.clone());
    click.connect_released(move |gesture, _, x, y| {
        if target_click.is_readonly() {
            dragged_flag.set(false);
            return;
        }
        if dragged_flag.take() {
            return;
        }
        let Some(sc_click) = sc_click.upgrade() else {
            return;
        };
        let picked = gesture
            .widget()
            .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
        if !is_interactive_target(picked, &sc_click)
            && !target_click.selection_is_empty()
        {
            target_click.clear_selection();
        }
    });
    scroller.add_controller(click);

    let drag = gtk::GestureDrag::new();
    let active = Rc::new(Cell::new(false));
    let moved = Rc::new(Cell::new(false));
    let start_pt = Rc::new(Cell::new((0.0_f32, 0.0_f32)));

    let (act_b, moved_b, start_b, just_b) = (
        active.clone(),
        moved.clone(),
        start_pt.clone(),
        just_dragged.clone(),
    );
    let (sc_b, ov_b, target_b) = (
        scroller.downgrade(),
        tab_overlay.downgrade(),
        target.clone(),
    );
    drag.connect_drag_begin(move |gesture, x, y| {
        just_b.set(false);
        moved_b.set(false);
        if target_b.is_readonly() {
            act_b.set(false);
            return;
        }
        let (Some(widget), Some(sc_b), Some(ov_b)) =
            (gesture.widget(), sc_b.upgrade(), ov_b.upgrade())
        else {
            act_b.set(false);
            return;
        };
        let picked = widget.pick(x, y, gtk::PickFlags::DEFAULT);
        if is_interactive_target(picked, &sc_b) {
            act_b.set(false);
            return;
        }
        let at = graphene::Point::new(x as f32, y as f32);
        let pt = widget
            .compute_point(&ov_b, &at)
            .unwrap_or_else(graphene::Point::zero);
        start_b.set((pt.x(), pt.y()));
        let ctrl_mod = gesture
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK);
        target_b.begin_drag(ctrl_mod);
        act_b.set(true);
    });

    let (act_u, moved_u, start_u, just_u) =
        (active.clone(), moved.clone(), start_pt, just_dragged);
    let (ov_u, band_u, target_u) = (
        tab_overlay.downgrade(),
        rubberband.downgrade(),
        target.clone(),
    );
    drag.connect_drag_update(move |_, dx, dy| {
        if !act_u.get() || (dx.abs() <= 4.0 && dy.abs() <= 4.0) {
            return;
        }
        let (Some(ov_u), Some(band_u)) = (ov_u.upgrade(), band_u.upgrade())
        else {
            return;
        };
        just_u.set(true);
        moved_u.set(true);
        let (sx, sy) = start_u.get();
        let (ex, ey) = (sx + dx as f32, sy + dy as f32);
        let rect = Rect {
            left: sx.min(ex),
            top: sy.min(ey),
            right: sx.max(ex),
            bottom: sy.max(ey),
        };
        band_u.set_margin_start((rect.left as i32).max(0));
        band_u.set_margin_top((rect.top as i32).max(0));
        band_u.set_size_request(
            (rect.right - rect.left).max(1.0) as i32,
            (rect.bottom - rect.top).max(1.0) as i32,
        );
        band_u.set_visible(true);
        target_u.update_drag(rect, &ov_u);
    });

    let (band_e, target_e) = (rubberband.downgrade(), target);
    drag.connect_drag_end(move |_, _, _| {
        let was_active = active.replace(false);
        let did_move = moved.replace(false);
        if let Some(band_e) = band_e.upgrade() {
            band_e.set_visible(false);
        }
        if was_active && did_move {
            target_e.finish_drag();
        }
    });
    scroller.add_controller(drag);

    tab_overlay
}
