use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::graphene;
use relm4::gtk::prelude::*;

use super::dnd::{self, Zone};
use super::identicon::{label_identicon_widget, origin_id_widget};
use super::{
    clear, context_menu, on_click, scrolled, set_class, stack_icon_widget, Ctx,
};
use crate::app::Msg;
use crate::model::identicon::{
    is_always_icon_label, parse_origin_id_label, plan_label_compaction,
    should_compact_single, CompactSlot,
};
use crate::model::stage::{
    dragged_stage_height, is_collapsed_stage_visible,
    should_clear_stage_hover_mute, stage_expanded_height,
    stage_temp_rank_class, visible_stage_chip_count, StageEntry, StageId,
    StageShelf, Staged, STAGE_BAR_HEIGHT, STAGE_EXPANDED_MIN_HEIGHT,
    STAGE_RESIZE_HANDLE_HEIGHT, STAGE_RESIZE_HANDLE_MARGIN,
};
use crate::model::tags::{
    format_tags_for_clipboard, id_query, is_dir, item_title,
    tags_definition_query, types_definition_query,
};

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

fn point_y_in_container(
    widget: &impl IsA<gtk::Widget>,
    container: &gtk::Widget,
    x: f64,
    y: f64,
) -> f64 {
    let pt = graphene::Point::new(x as f32, y as f32);
    widget
        .compute_point(container, &pt)
        .map_or(y, |mapped| f64::from(mapped.y()))
}

struct StageChipView {
    button: gtk::Button,
    full_widget: gtk::Widget,
    compact_box: Option<gtk::Box>,
    slot: CompactSlot,
}

impl StageChipView {
    fn set_compacted(&self, compact: bool) {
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
}

pub(crate) struct StagePane {
    ctx: Ctx,
    pub(crate) root: gtk::Box,
    collapsed_sep: gtk::Separator,
    resize_handle: gtk::Box,
    toggle: gtk::Button,
    collapsed_scroll: gtk::ScrolledWindow,
    chips: gtk::Box,
    collapsed_chips: RefCell<Vec<StageChipView>>,
    last_collapsed_width: Cell<i32>,
    search_box: gtk::Box,
    search_entry: gtk::Entry,
    search_clear: gtk::Button,
    expanded_box: gtk::Box,
    expanded_scroll: gtk::ScrolledWindow,
    expanded_content: gtk::Box,
    expanded_chips: RefCell<Vec<StageChipView>>,
    last_expanded_width: Cell<i32>,
    dragging: Rc<Cell<bool>>,
    container: RefCell<Option<gtk::Widget>>,
    expanded_height: Cell<Option<i32>>,
    shown: RefCell<Option<StageShelf>>,
    seen_boost: Cell<Option<(StageId, u64)>>,
    pointer_pos: Cell<Option<(f64, f64)>>,
    mute_origin: Cell<Option<(f64, f64)>>,
}

fn with_pane(weak: &Weak<StagePane>, f: impl FnOnce(&Rc<StagePane>)) {
    if let Some(pane) = weak.upgrade() {
        f(&pane);
    }
}

impl StagePane {
    pub(crate) fn new(ctx: &Ctx) -> Rc<Self> {
        let tx = &ctx.tx;
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("stage-pane");
        root.set_vexpand(false);

        let collapsed_sep = gtk::Separator::new(gtk::Orientation::Horizontal);
        collapsed_sep.set_widget_name("stage-collapsed-separator");

        let resize_handle = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        resize_handle.set_widget_name("stage-resize-handle");
        resize_handle.add_css_class("stage-resize-handle");
        resize_handle.set_size_request(-1, STAGE_RESIZE_HANDLE_HEIGHT);
        resize_handle.set_margin_top(STAGE_RESIZE_HANDLE_MARGIN);
        resize_handle.set_margin_bottom(STAGE_RESIZE_HANDLE_MARGIN);
        resize_handle.set_vexpand(false);
        resize_handle.set_cursor_from_name(Some("ns-resize"));
        resize_handle.set_visible(false);
        let grip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        grip.add_css_class("stage-resize-grip");
        grip.set_hexpand(true);
        grip.set_halign(gtk::Align::Center);
        grip.set_valign(gtk::Align::Center);
        resize_handle.append(&grip);

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.set_size_request(-1, STAGE_BAR_HEIGHT);
        bar.set_margin_start(6);
        bar.set_margin_end(4);

        let toggle = gtk::Button::from_icon_name("go-up-symbolic");
        toggle.set_widget_name("stage-toggle");
        toggle.add_css_class("flat");
        toggle.set_valign(gtk::Align::Center);
        toggle.set_tooltip_text(Some("仮置きを展開"));

        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        chips.set_valign(gtk::Align::Center);
        let collapsed_scroll = gtk::ScrolledWindow::new();
        collapsed_scroll
            .set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        collapsed_scroll.set_hexpand(true);
        collapsed_scroll.set_propagate_natural_height(true);
        collapsed_scroll.set_child(Some(&chips));
        collapsed_scroll.set_widget_name("stage-collapsed-scroll");

        let search_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        search_box.add_css_class("stage-search-box");
        search_box.set_hexpand(true);
        search_box.set_valign(gtk::Align::Center);
        search_box.set_visible(false);
        let lens = gtk::Image::from_icon_name("system-search-symbolic");
        lens.add_css_class("finder-lens");
        let search_entry = gtk::Entry::new();
        search_entry.set_widget_name("stage-search");
        search_entry.set_placeholder_text(Some("仮置きを絞り込み..."));
        search_entry.set_has_frame(false);
        search_entry.set_hexpand(true);
        let search_clear = gtk::Button::from_icon_name("edit-clear-symbolic");
        search_clear.add_css_class("flat");
        search_clear.add_css_class("compact-pill-btn");
        search_clear.set_tooltip_text(Some("入力を消す"));
        search_clear.set_opacity(0.0);
        search_clear.set_sensitive(false);
        search_box.append(&lens);
        search_box.append(&search_entry);
        search_box.append(&search_clear);

        bar.append(&toggle);
        bar.append(&collapsed_scroll);
        bar.append(&search_box);

        let expanded_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        expanded_box.set_widget_name("stage-expanded");
        expanded_box.set_vexpand(false);
        expanded_box.set_visible(false);
        expanded_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let expanded_content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        expanded_content.set_margin_top(6);
        expanded_content.set_margin_bottom(6);
        expanded_content.set_margin_start(8);
        expanded_content.set_margin_end(8);
        let expanded_scroll = scrolled(&expanded_content, false);
        expanded_box.append(&expanded_scroll);

        root.append(&collapsed_sep);
        root.append(&resize_handle);
        root.append(&bar);
        root.append(&expanded_box);
        dnd::drop_target(&root, tx, || Zone::Stage);

        let pane = Rc::new(Self {
            ctx: ctx.clone(),
            root,
            collapsed_sep,
            resize_handle,
            toggle,
            collapsed_scroll,
            chips,
            collapsed_chips: RefCell::default(),
            last_collapsed_width: Cell::new(0),
            search_box,
            search_entry,
            search_clear,
            expanded_box,
            expanded_scroll,
            expanded_content,
            expanded_chips: RefCell::default(),
            last_expanded_width: Cell::new(0),
            dragging: Rc::new(Cell::new(false)),
            container: RefCell::default(),
            expanded_height: Cell::new(None),
            shown: RefCell::default(),
            seen_boost: Cell::new(None),
            pointer_pos: Cell::new(None),
            mute_origin: Cell::new(None),
        });
        pane.wire_controls();
        pane
    }

    pub(crate) fn is_expanded(&self) -> bool {
        self.expanded_box.is_visible()
    }

    fn is_hover_muted(&self) -> bool {
        self.root.has_css_class("stage-hover-muted")
    }

    fn wire_resize_drag(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let state = Rc::new(Cell::new(None::<(i32, f64)>));

        let (pane_b, state_b) = (Rc::downgrade(self), state.clone());
        drag.connect_drag_begin(move |gesture, x, y| {
            let Some(pane) = pane_b.upgrade() else {
                state_b.set(None);
                return;
            };
            let guard = pane.container.borrow();
            let (Some(handle), Some(container)) =
                (gesture.widget(), guard.as_ref())
            else {
                state_b.set(None);
                return;
            };
            let start_h =
                pane.expanded_box.height().max(STAGE_EXPANDED_MIN_HEIGHT);
            let start_y = point_y_in_container(&handle, container, x, y);
            state_b.set(Some((start_h, start_y)));
        });

        let (pane_u, state_u) = (Rc::downgrade(self), state.clone());
        drag.connect_drag_update(move |gesture, dx, dy| {
            let (Some(pane), Some((start_h, start_y))) =
                (pane_u.upgrade(), state_u.get())
            else {
                return;
            };
            let guard = pane.container.borrow();
            let (Some(handle), Some(container)) =
                (gesture.widget(), guard.as_ref())
            else {
                return;
            };
            let (sx, sy) = gesture.start_point().unwrap_or((0.0, 0.0));
            let cur_y =
                point_y_in_container(&handle, container, sx + dx, sy + dy);
            let next = dragged_stage_height(
                start_h,
                cur_y - start_y,
                container.height(),
            );
            pane.expanded_height.set(Some(next));
            pane.expanded_box.set_size_request(-1, next);
        });

        drag.connect_drag_end(move |_, _, _| state.set(None));
        self.resize_handle.add_controller(drag);
    }

    fn set_hover_muted(&self, muted: bool) {
        self.mute_origin
            .set(if muted { self.pointer_pos.get() } else { None });
        set_class(&self.root, "stage-hover-muted", muted);
    }

    fn wire_hover_mute(self: &Rc<Self>) {
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);

        let pane_enter = Rc::downgrade(self);
        motion.connect_enter(move |_, x, y| {
            with_pane(&pane_enter, |pane| {
                pane.pointer_pos.set(Some((x, y)));
                if pane.is_hover_muted() && pane.mute_origin.get().is_none() {
                    pane.mute_origin.set(Some((x, y)));
                }
            });
        });

        let pane_move = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            with_pane(&pane_move, |pane| {
                let pos = (x, y);
                pane.pointer_pos.set(Some(pos));
                if !pane.is_hover_muted() {
                    return;
                }
                if pane.mute_origin.get().is_none() {
                    pane.mute_origin.set(Some(pos));
                } else if should_clear_stage_hover_mute(
                    pane.mute_origin.get(),
                    pos,
                ) {
                    pane.set_hover_muted(false);
                }
            });
        });

        let pane_leave = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            with_pane(&pane_leave, |pane| {
                pane.pointer_pos.set(None);
                pane.set_hover_muted(false);
            });
        });

        self.root.add_controller(motion);
    }

    fn wire_controls(self: &Rc<Self>) {
        self.wire_resize_drag();
        self.wire_hover_mute();
        let pane_toggle = Rc::downgrade(self);
        self.toggle.connect_clicked(move |_| {
            with_pane(&pane_toggle, |pane| pane.toggle_expanded());
        });

        let pane_search = Rc::downgrade(self);
        self.search_entry.connect_changed(move |_| {
            with_pane(&pane_search, |pane| pane.render_expanded(None));
        });

        let pane_resize = Rc::downgrade(self);
        let pane_page = Rc::downgrade(self);
        let collapsed_hadj = self.collapsed_scroll.hadjustment();
        collapsed_hadj.connect_changed(move |_| {
            with_pane(&pane_resize, |pane| {
                pane.sync_collapsed_visibility(false);
            });
        });
        collapsed_hadj.connect_notify_local(Some("page-size"), move |_, _| {
            with_pane(&pane_page, |pane| pane.sync_collapsed_visibility(false));
        });

        let pane_exp = Rc::downgrade(self);
        self.expanded_scroll.hadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                with_pane(&pane_exp, |pane| {
                    pane.sync_expanded_compaction(false);
                });
            },
        );

        let entry_clear = self.search_entry.clone();
        self.search_clear.connect_clicked(move |_| {
            entry_clear.set_text("");
        });

        let keys = gtk::EventControllerKey::new();
        let entry_esc = self.search_entry.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape && !entry_esc.text().is_empty() {
                entry_esc.set_text("");
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.search_entry.add_controller(keys);
    }

    pub(crate) fn bind_container(&self, container: &impl IsA<gtk::Widget>) {
        self.container.replace(Some(container.upcast_ref().clone()));
    }

    fn sync_collapsed_visibility(&self, force: bool) {
        if self.is_expanded() {
            return;
        }
        let avail = self.collapsed_scroll.width();
        if !force && avail == self.last_collapsed_width.get() {
            return;
        }
        if !force && avail <= 0 {
            return;
        }
        self.last_collapsed_width.set(avail);
        let chips = self.collapsed_chips.borrow();
        let slots: Vec<CompactSlot> = chips.iter().map(|v| v.slot).collect();
        let compacted = plan_label_compaction(&slots, 6, avail);
        let mut widths = Vec::with_capacity(chips.len());
        for (view, &compact) in chips.iter().zip(&compacted) {
            view.set_compacted(compact);
            widths.push(if compact {
                view.slot.compact_width
            } else {
                view.slot.full_width
            });
        }
        let shown = visible_stage_chip_count(&widths, 6, avail);
        for (idx, view) in chips.iter().enumerate() {
            let visible = idx < shown;
            if view.button.is_visible() != visible {
                view.button.set_visible(visible);
            }
        }
    }

    fn sync_expanded_compaction(&self, force: bool) {
        if !self.is_expanded() {
            return;
        }
        let width = self.expanded_scroll.width();
        if width <= 0 || (!force && width == self.last_expanded_width.get()) {
            return;
        }
        self.last_expanded_width.set(width);
        let max_w = (width - 28).max(1);
        for view in self.expanded_chips.borrow().iter() {
            view.set_compacted(should_compact_single(view.slot, max_w));
        }
    }

    pub(crate) fn toggle_expanded(self: &Rc<Self>) {
        let next = !self.is_expanded();
        self.ctx.panel.close_inside(&self.root);
        self.toggle.set_icon_name(if next {
            "go-down-symbolic"
        } else {
            "go-up-symbolic"
        });
        self.toggle.set_tooltip_text(Some(if next {
            "仮置きを折りたたむ"
        } else {
            "仮置きを展開"
        }));
        self.collapsed_sep.set_visible(!next);
        self.resize_handle.set_visible(next);
        self.collapsed_scroll.set_visible(!next);
        self.search_box.set_visible(next);
        self.expanded_box.set_visible(next);
        if next {
            self.render_expanded(None);
            let container_h =
                self.container.borrow().as_ref().map_or(0, |c| c.height());
            let height =
                stage_expanded_height(container_h, self.expanded_height.get());
            self.expanded_height.set(Some(height));
            self.expanded_box.set_size_request(-1, height);
        } else {
            self.expanded_box.set_size_request(-1, -1);
            let pane = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                with_pane(&pane, |p| p.sync_collapsed_visibility(true));
            });
        }
    }

    fn build_chip(
        &self,
        entry: &StageEntry,
        is_temp: bool,
        glow: bool,
    ) -> StageChipView {
        let full_text = entry.staged.text();
        let placed = gtk::Button::new();
        placed.set_tooltip_text(Some(&entry.staged.tooltip()));
        let compact_parts = entry.staged.compact_parts();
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
                gtk::Label::new(Some(&full_text)).upcast()
            };
        let mut label_chars = 0usize;
        let mut always_compact = false;
        let compact_box =
            if let Some((prefix, lbl_text, suffix)) = compact_parts {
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
                Some(cbox)
            } else {
                None
            };
        if !is_temp || entry.staged.is_stack() || compact_box.is_some() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            if !is_temp {
                let pin = gtk::Image::from_icon_name("view-pin-symbolic");
                pin.set_pixel_size(12);
                pin.add_css_class("stage-pin-icon");
                pin.set_widget_name("stage-pin-icon");
                row.append(&pin);
            }
            if entry.staged.is_stack() {
                row.append(&stack_icon_widget(18));
            }
            row.append(&full_widget);
            if let Some(cbox) = &compact_box {
                row.append(cbox);
            }
            placed.set_child(Some(&row));
        } else {
            placed.set_child(Some(&full_widget));
        }
        let is_stack = entry.staged.is_stack();
        if is_stack {
            placed.add_css_class("stack-chip");
        } else {
            placed.add_css_class("tag-chip");
        }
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
        let (tx_click, click_id) = (self.ctx.tx.clone(), entry.id);
        placed.connect_clicked(move |_| {
            if is_items && shift_held.take() {
                tx_click.emit(Msg::StageAddToSelection(click_id));
            } else {
                tx_click.emit(Msg::StagedClicked(click_id));
            }
        });

        let payload = entry.staged.payload(entry.id);
        let entry_id = entry.id;
        if let Staged::Items(items) = &entry.staged {
            let target_ids: Vec<_> =
                items.iter().map(|(item_id, _)| *item_id).collect();
            let single_dir_badge = if let [only_id] = target_ids.as_slice() {
                self.ctx.db.items(&id_query(&[*only_id])).ok().and_then(
                    |list| {
                        list.into_iter().find(|it| is_dir(it)).map(|it| {
                            format!("{} へ移動 / コピー", item_title(&it))
                        })
                    },
                )
            } else {
                None
            };
            placed.add_css_class("stage-item-drop-target");
            dnd::drop_target_with_hover(
                &placed,
                &self.ctx.tx,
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
                        Some(
                            dnd::Payload::Items(_)
                                | dnd::Payload::StagedItems(_, _)
                        )
                    );
                    if is_item_drag {
                        if let Some(text) = &single_dir_badge {
                            dnd::preview_active_badge(Some(text));
                        }
                    }
                },
            );
        }
        if glow {
            schedule_stage_boost_flash(&placed, is_stack);
        }
        if is_temp {
            let rank_class = stage_temp_rank_class(entry.rank);
            placed.add_css_class("stage-temp");
            placed.add_css_class(rank_class);
            let (btn_ref, dragging_b, tx_b, id) = (
                placed.clone(),
                self.dragging.clone(),
                self.ctx.tx.clone(),
                entry.id,
            );
            let (dragging_e, tx_e) =
                (self.dragging.clone(), self.ctx.tx.clone());
            dnd::stage_drag_source(
                &placed,
                payload.clone(),
                &full_text,
                move || {
                    btn_ref.remove_css_class("stage-temp");
                    btn_ref.remove_css_class("stage-rank-boost");
                    btn_ref.remove_css_class("stage-rank-boost-stack");
                    btn_ref.remove_css_class("stage-boost-pulsing");
                    btn_ref.remove_css_class(rank_class);
                    btn_ref.add_css_class("stage-pinned");
                    dragging_b.set(true);
                    tx_b.emit(Msg::PromoteStage(id));
                },
                move || {
                    dragging_e.set(false);
                    tx_e.emit(Msg::Refresh);
                },
            );
        } else {
            placed.add_css_class("stage-pinned");
            dnd::chip_source(&placed, payload.clone(), &full_text);
        }
        let show_as_item = match &entry.staged {
            Staged::Tags(tags) => tags_definition_query(tags),
            Staged::Types(types) => types_definition_query(types),
            Staged::Items(_) => None,
        };
        let copy_text = match &entry.staged {
            Staged::Tags(tags) => format_tags_for_clipboard(tags),
            _ => None,
        };
        context_menu(&placed, &self.ctx, move |panel, tx| {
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
        let slot = if let Some(cbox) = &compact_box {
            full_widget.set_visible(true);
            cbox.set_visible(false);
            let (_, full_width, _, _) =
                placed.measure(gtk::Orientation::Horizontal, -1);
            full_widget.set_visible(false);
            cbox.set_visible(true);
            let (_, compact_width, _, _) =
                placed.measure(gtk::Orientation::Horizontal, -1);
            full_widget.set_visible(!always_compact);
            cbox.set_visible(always_compact);
            CompactSlot {
                full_width,
                compact_width,
                label_chars,
                compactable: true,
                always_compact,
            }
        } else {
            let (_, full_width, _, _) =
                placed.measure(gtk::Orientation::Horizontal, -1);
            CompactSlot {
                full_width,
                compact_width: full_width,
                label_chars: 0,
                compactable: false,
                always_compact: false,
            }
        };
        StageChipView {
            button: placed,
            full_widget,
            compact_box,
            slot,
        }
    }

    fn render_collapsed(
        self: &Rc<Self>,
        shelf: &StageShelf,
        boost_id: Option<StageId>,
    ) {
        clear(&self.chips);
        let mut views = Vec::new();
        for entry in shelf.explicit() {
            let glow = boost_id == Some(entry.id);
            let view = self.build_chip(entry, false, glow);
            self.chips.append(&view.button);
            views.push(view);
        }
        for entry in shelf
            .temp()
            .iter()
            .filter(|entry| is_collapsed_stage_visible(entry.rank))
        {
            let glow = boost_id == Some(entry.id);
            let view = self.build_chip(entry, true, glow);
            self.chips.append(&view.button);
            views.push(view);
        }
        self.collapsed_chips.replace(views);
        self.sync_collapsed_visibility(true);
        let pane = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            with_pane(&pane, |p| p.sync_collapsed_visibility(true));
        });
    }

    fn expanded_section(
        &self,
        title: &str,
        entries: &[(&StageEntry, bool)],
        boost_id: Option<StageId>,
        out: &mut Vec<StageChipView>,
    ) {
        let heading = gtk::Label::new(Some(title));
        heading.add_css_class("stage-section-label");
        heading.set_halign(gtk::Align::Start);
        self.expanded_content.append(&heading);

        let flow = gtk::FlowBox::new();
        flow.set_selection_mode(gtk::SelectionMode::None);
        flow.set_max_children_per_line(12);
        flow.set_row_spacing(6);
        flow.set_column_spacing(6);
        flow.set_halign(gtk::Align::Fill);
        for (entry, is_temp) in entries {
            let glow = boost_id == Some(entry.id);
            let view = self.build_chip(entry, *is_temp, glow);
            flow.insert(&view.button, -1);
            out.push(view);
        }
        self.expanded_content.append(&flow);
    }

    fn render_expanded(self: &Rc<Self>, boost_id: Option<StageId>) {
        let query = self.search_entry.text().to_string();
        let has_query = !query.trim().is_empty();
        self.search_clear
            .set_opacity(if has_query { 1.0 } else { 0.0 });
        self.search_clear.set_sensitive(has_query);

        clear(&self.expanded_content);
        self.expanded_chips.borrow_mut().clear();
        let guard = self.shown.borrow();
        let Some(shelf) = guard.as_ref() else {
            return;
        };
        let explicit: Vec<(&StageEntry, bool)> = shelf
            .explicit()
            .iter()
            .filter(|e| e.staged.matches_filter(&query))
            .map(|e| (e, false))
            .collect();
        let temp: Vec<(&StageEntry, bool)> = shelf
            .temp()
            .iter()
            .filter(|e| e.staged.matches_filter(&query))
            .map(|e| (e, true))
            .collect();
        if explicit.is_empty() && temp.is_empty() {
            let msg = if has_query {
                "該当する項目がありません"
            } else {
                "仮置き・一時配置はありません"
            };
            let empty = gtk::Label::new(Some(msg));
            empty.set_halign(gtk::Align::Start);
            empty.set_opacity(0.65);
            self.expanded_content.append(&empty);
            return;
        }
        let mut views = Vec::new();
        if !explicit.is_empty() {
            let title = format!("仮置き ({})", explicit.len());
            self.expanded_section(&title, &explicit, boost_id, &mut views);
        }
        if !temp.is_empty() {
            let title =
                format!("一時配置 ({}) — ドラッグで仮置きへ昇格", temp.len());
            self.expanded_section(&title, &temp, boost_id, &mut views);
        }
        self.expanded_chips.replace(views);
        self.sync_expanded_compaction(true);
        let pane = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            with_pane(&pane, |p| p.sync_expanded_compaction(true));
        });
    }

    pub(crate) fn show(self: &Rc<Self>, shelf: &StageShelf) {
        if self.dragging.get() {
            return;
        }
        if self.shown.borrow().as_ref() == Some(shelf) {
            return;
        }
        self.shown.replace(Some(shelf.clone()));
        let next_boost = shelf.last_boosted();
        let boost_id = next_boost
            .filter(|boost| Some(*boost) != self.seen_boost.get())
            .map(|(id, _)| id);
        self.seen_boost.set(next_boost);
        if boost_id.is_some() && shelf.last_boost_mutes_hover() {
            self.set_hover_muted(true);
        }
        self.ctx.panel.close_inside(&self.root);
        self.render_collapsed(shelf, boost_id);
        if self.is_expanded() {
            self.render_expanded(boost_id);
        }
    }

    #[cfg(test)]
    pub(crate) fn chips_box(&self) -> &gtk::Box {
        &self.chips
    }

    #[cfg(test)]
    pub(crate) fn set_search_text(&self, text: &str) {
        self.search_entry.set_text(text);
    }
}
