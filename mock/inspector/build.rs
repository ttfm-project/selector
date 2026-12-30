use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::finder::{
    clear_window_focus, finder_has_focus, should_clear_finder_focus, Finder,
};
use super::library::{build_trash_button, AddButton};
use super::listing::{
    chip_wrap, sync_wrap_compaction, wire_wrap_compaction,
    AttachedCollapseState, Listing,
};
use super::modes::{ModeControllerInit, SideModeController};
use super::rubberband::{attach_rubberband, SideRubberband};
use super::selection::{
    ChipEntry, TagSelectionController, TypeChipEntry, TypeSelectionController,
};
use super::tag_editor::{TagInlineEditor, TypeInlineEditor};
use super::{load_at_bottom, page, Side, SideAddKind, TagList};
use crate::app::Msg;
use crate::domain::dnd::{Origin, Payload};
use crate::domain::selection::{TagSelection, TypeSelection};
use crate::domain::tags::{can_untag, format_tag_display, format_tag_label};
use crate::domain::{QueryCompleter, TagCatalog};
use crate::focus::tag_area::model::{
    hit_test_cloud_groups, hit_test_vertical_groups, GroupBound,
};
use crate::kit::dnd::{self, Zone};
use crate::kit::wrap_box::WrapBox;
use crate::kit::{context_menu, set_class, UiShell};
use crate::query_bar::QueryChipStates;

fn inspector_payload_untaggable(payload: &Payload) -> Option<bool> {
    match payload {
        Payload::Tag(t, Origin::Inspector) => Some(can_untag(&t.tag_type())),
        Payload::Tags(ts, Origin::Inspector) => {
            Some(!ts.is_empty() && ts.iter().all(|t| can_untag(&t.tag_type())))
        }
        _ => None,
    }
}

fn payload_first_tag(payload: &Payload) -> Option<&TypedTag> {
    match payload {
        Payload::Tag(t, _) => Some(t),
        Payload::Tags(ts, _) => ts.first(),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SideDropChoice {
    TypeBetween(usize),
    TagInFrame {
        frame_idx: usize,
        insert_before: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SideGhostKey {
    TypeBetween(usize),
    TagInFrame {
        frame_idx: usize,
        insert_before: usize,
    },
    TagFlat(usize),
    TypeFlat(usize),
}

type SideGhostSlot =
    RefCell<Option<(SideGhostKey, relm4::gtk::glib::WeakRef<gtk::Widget>)>>;

struct FrameDropInfo {
    tag_type: TagType,
    bound: GroupBound,
    frame_widget: gtk::Widget,
    flow: Option<WrapBox>,
    tags: Vec<TypedTag>,
    tag_bounds: Vec<GroupBound>,
    tag_anchors: Vec<gtk::Widget>,
}

struct SideDropSnapshot {
    vadj: f64,
    grouped: bool,
    type_mode: bool,
    frames: Vec<FrameDropInfo>,
    flat_tags: Vec<TypedTag>,
    flat_types: Vec<TagType>,
    flat_bounds: Vec<GroupBound>,
    flat_anchors: Vec<gtk::Widget>,
}

fn hit_test_side_grouped_drop(
    frames: &[(TagType, GroupBound, Vec<GroupBound>)],
    drag_type: Option<&TagType>,
    x: f64,
    y: f64,
) -> SideDropChoice {
    if let Some(dty) = drag_type {
        for (fidx, (fty, fb, tag_bounds)) in frames.iter().enumerate() {
            let inside =
                x >= fb.x && x <= fb.x + fb.w && y >= fb.y && y <= fb.y + fb.h;
            if fty == dty && inside {
                let idx = hit_test_cloud_groups(tag_bounds, x, y);
                return SideDropChoice::TagInFrame {
                    frame_idx: fidx,
                    insert_before: idx,
                };
            }
        }
    }
    let group_bounds: Vec<GroupBound> =
        frames.iter().map(|(_, b, _)| b.clone()).collect();
    SideDropChoice::TypeBetween(hit_test_vertical_groups(&group_bounds, y))
}

fn build_side_ghost(
    payload: &Payload,
    label_only: bool,
    inline: bool,
) -> gtk::Box {
    let text = match payload_first_tag(payload) {
        Some(t) if label_only => format_tag_label(t),
        Some(t) => format_tag_display(t),
        None => String::new(),
    };
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_widget_name("fc-drop-ghost");
    row.add_css_class("fc-drop-ghost");
    if inline {
        row.add_css_class("fc-cloud-item");
    } else {
        row.set_margin_top(2);
        row.set_margin_bottom(2);
    }
    row.set_can_target(false);
    let lbl = gtk::Label::new(Some(&text));
    lbl.set_xalign(0.0);
    lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    row.append(&lbl);
    row
}

fn clear_side_ghost(slot: &SideGhostSlot) {
    let Some((_, weak)) = slot.borrow_mut().take() else {
        return;
    };
    let Some(w) = weak.upgrade() else {
        return;
    };
    let Some(parent) = w.parent() else {
        return;
    };
    if let Ok(bx) = parent.clone().downcast::<gtk::Box>() {
        bx.remove(&w);
    } else if parent.is::<WrapBox>() {
        w.unparent();
        parent.queue_resize();
    }
}

fn widget_bound_in(
    w: &impl IsA<gtk::Widget>,
    scroller: &gtk::ScrolledWindow,
    group_idx: usize,
    tag_type: TagType,
) -> Option<GroupBound> {
    let b = w.compute_bounds(scroller)?;
    Some(GroupBound {
        group_idx,
        tag_type,
        x: f64::from(b.x()),
        y: f64::from(b.y()),
        w: f64::from(b.width()),
        h: f64::from(b.height()),
    })
}

fn snapshot_side_drop(
    scroller: &gtk::ScrolledWindow,
    grouped_frames: &gtk::Box,
    grouped: bool,
    type_mode: bool,
    tag_chips: &RefCell<Vec<ChipEntry>>,
    type_chips: &RefCell<Vec<TypeChipEntry>>,
) -> SideDropSnapshot {
    let vadj = scroller.vadjustment().value();
    let mut snap = SideDropSnapshot {
        vadj,
        grouped,
        type_mode,
        frames: Vec::new(),
        flat_tags: Vec::new(),
        flat_types: Vec::new(),
        flat_bounds: Vec::new(),
        flat_anchors: Vec::new(),
    };
    if grouped {
        let chips = tag_chips.borrow();
        let mut cur = grouped_frames.first_child();
        while let Some(w) = cur {
            cur = w.next_sibling();
            let name = w.widget_name();
            let Some(ty_str) = name.strip_prefix("side-type-group-") else {
                continue;
            };
            let tag_type = TagType::from(ty_str);
            let Some(bound) = widget_bound_in(
                &w,
                scroller,
                snap.frames.len(),
                tag_type.clone(),
            ) else {
                continue;
            };
            let flow = w.first_child().and_downcast::<WrapBox>();
            let mut tags = Vec::new();
            let mut tag_bounds = Vec::new();
            let mut tag_anchors = Vec::new();
            for entry in chips.iter() {
                let chip_w = &entry.compact.root;
                if !chip_w.get_visible() || !chip_w.is_ancestor(&w) {
                    continue;
                }
                if let Some(cb) = widget_bound_in(
                    chip_w,
                    scroller,
                    tags.len(),
                    entry.tag.tag_type(),
                ) {
                    tags.push(entry.tag.clone());
                    tag_bounds.push(cb);
                    tag_anchors.push(chip_w.clone().upcast());
                }
            }
            snap.frames.push(FrameDropInfo {
                tag_type,
                bound,
                frame_widget: w,
                flow,
                tags,
                tag_bounds,
                tag_anchors,
            });
        }
        return snap;
    }
    if type_mode {
        for entry in type_chips.borrow().iter() {
            if !entry.widget.get_visible() {
                continue;
            }
            if let Some(b) = widget_bound_in(
                &entry.widget,
                scroller,
                snap.flat_types.len(),
                entry.tag_type.clone(),
            ) {
                snap.flat_types.push(entry.tag_type.clone());
                snap.flat_bounds.push(b);
                snap.flat_anchors.push(entry.widget.clone().upcast());
            }
        }
        return snap;
    }
    for entry in tag_chips.borrow().iter() {
        let chip_w = &entry.compact.root;
        if !chip_w.get_visible() {
            continue;
        }
        if let Some(b) = widget_bound_in(
            chip_w,
            scroller,
            snap.flat_tags.len(),
            entry.tag.tag_type(),
        ) {
            snap.flat_tags.push(entry.tag.clone());
            snap.flat_bounds.push(b);
            snap.flat_anchors.push(chip_w.clone().upcast());
        }
    }
    snap
}

fn ensure_side_snapshot<'a>(
    slot: &'a RefCell<Option<SideDropSnapshot>>,
    ghost_slot: &SideGhostSlot,
    sc: &gtk::ScrolledWindow,
    gf: &gtk::Box,
    grouped: bool,
    type_mode: bool,
    tc: &RefCell<Vec<ChipEntry>>,
    ty: &RefCell<Vec<TypeChipEntry>>,
) -> std::cell::Ref<'a, SideDropSnapshot> {
    let vadj = sc.vadjustment().value();
    let stale = slot.borrow().as_ref().is_none_or(|s| {
        s.grouped != grouped
            || s.type_mode != type_mode
            || (s.vadj - vadj).abs() > 0.5
    });
    if stale {
        clear_side_ghost(ghost_slot);
        let fresh = snapshot_side_drop(sc, gf, grouped, type_mode, tc, ty);
        slot.replace(Some(fresh));
    }
    std::cell::Ref::map(slot.borrow(), |opt| opt.as_ref().unwrap())
}

fn resolve_side_key(
    snap: &SideDropSnapshot,
    payload: &Payload,
    x: f64,
    y: f64,
) -> SideGhostKey {
    if snap.grouped {
        let drag_type = payload_first_tag(payload).map(TypedTag::tag_type);
        let frame_inputs: Vec<_> = snap
            .frames
            .iter()
            .map(|f| {
                (f.tag_type.clone(), f.bound.clone(), f.tag_bounds.clone())
            })
            .collect();
        return match hit_test_side_grouped_drop(
            &frame_inputs,
            drag_type.as_ref(),
            x,
            y,
        ) {
            SideDropChoice::TypeBetween(idx) => SideGhostKey::TypeBetween(idx),
            SideDropChoice::TagInFrame {
                frame_idx,
                insert_before,
            } => SideGhostKey::TagInFrame {
                frame_idx,
                insert_before,
            },
        };
    }
    let idx = hit_test_cloud_groups(&snap.flat_bounds, x, y);
    if snap.type_mode {
        SideGhostKey::TypeFlat(idx)
    } else {
        SideGhostKey::TagFlat(idx)
    }
}

fn insert_ghost_into_wrap(
    wrap: &WrapBox,
    ghost: &gtk::Box,
    anchor: Option<&gtk::Widget>,
) {
    if let Some(a) = anchor {
        ghost.insert_before(wrap, Some(a));
    } else {
        wrap.append(ghost);
    }
    wrap.queue_resize();
}

fn mount_side_ghost(
    snap: &SideDropSnapshot,
    key: &SideGhostKey,
    payload: &Payload,
    gf: &gtk::Box,
    tf: &WrapBox,
) -> Option<gtk::Widget> {
    match key {
        SideGhostKey::TypeBetween(idx) => {
            let g = build_side_ghost(payload, false, false);
            let anchor = snap.frames.get(*idx).map(|f| &f.frame_widget);
            let prev = anchor.and_then(|a| a.prev_sibling());
            if anchor.is_some() {
                gf.insert_child_after(&g, prev.as_ref());
            } else {
                gf.append(&g);
            }
            Some(g.upcast())
        }
        SideGhostKey::TagInFrame {
            frame_idx,
            insert_before,
        } => {
            let frame = snap.frames.get(*frame_idx)?;
            let flow = frame.flow.as_ref()?;
            let g = build_side_ghost(payload, true, true);
            let anchor = frame.tag_anchors.get(*insert_before);
            insert_ghost_into_wrap(flow, &g, anchor);
            Some(g.upcast())
        }
        SideGhostKey::TagFlat(idx) | SideGhostKey::TypeFlat(idx) => {
            let g = build_side_ghost(payload, false, true);
            let anchor = snap.flat_anchors.get(*idx);
            insert_ghost_into_wrap(tf, &g, anchor);
            Some(g.upcast())
        }
    }
}

fn drop_zone_for_key(snap: &SideDropSnapshot, key: SideGhostKey) -> Zone {
    match key {
        SideGhostKey::TypeBetween(idx) => Zone::SideAt {
            ordered_types: snap
                .frames
                .iter()
                .map(|f| f.tag_type.clone())
                .collect(),
            insert_before: idx,
        },
        SideGhostKey::TagInFrame {
            frame_idx,
            insert_before,
        } => {
            let ordered_tags = snap
                .frames
                .get(frame_idx)
                .map(|f| f.tags.clone())
                .unwrap_or_default();
            Zone::SideTagAt {
                ordered_tags,
                insert_before,
            }
        }
        SideGhostKey::TagFlat(idx) => Zone::SideTagAt {
            ordered_tags: snap.flat_tags.clone(),
            insert_before: idx,
        },
        SideGhostKey::TypeFlat(idx) => Zone::SideAt {
            ordered_types: snap.flat_types.clone(),
            insert_before: idx,
        },
    }
}

fn side_payload_type() -> relm4::gtk::glib::Type {
    let provider =
        dnd::provider(Payload::Type(TagType::from("_"), Origin::Library), &[]);
    *provider
        .formats()
        .types()
        .iter()
        .find(|t| t.name() == "SelectorPayload")
        .expect("SelectorPayload type must be registered")
}

#[allow(clippy::too_many_arguments)]
fn attach_side_scroll_drop(
    tags_scroll: &gtk::ScrolledWindow,
    grouped_frames: &gtk::Box,
    tags_flow: &WrapBox,
    modes: &super::modes::SideModeController,
    tag_chips: &Rc<RefCell<Vec<ChipEntry>>>,
    type_chips: &Rc<RefCell<Vec<TypeChipEntry>>>,
    ghost_slot: &Rc<SideGhostSlot>,
    snap_slot: &Rc<RefCell<Option<SideDropSnapshot>>>,
    shell: &UiShell,
) {
    let target = gtk::DropTarget::new(
        side_payload_type(),
        relm4::gtk::gdk::DragAction::COPY,
    );
    let m_acc = modes.downgrade();
    target.connect_accept(move |_, _| {
        let Some(m) = m_acc.upgrade() else {
            return false;
        };
        if m.is_preview_readonly() || !dnd::is_focus_active() {
            return false;
        }
        dnd::active_drag()
            .and_then(|p| inspector_payload_untaggable(&p))
            .unwrap_or(false)
    });
    let update_ghost = {
        let (sc_w, gf_w, tf_w, m_w, tc_w, ty_w, gs_w, sn_w) = (
            tags_scroll.downgrade(),
            grouped_frames.downgrade(),
            tags_flow.downgrade(),
            modes.downgrade(),
            Rc::downgrade(tag_chips),
            Rc::downgrade(type_chips),
            Rc::downgrade(ghost_slot),
            Rc::downgrade(snap_slot),
        );
        Rc::new(move |x: f64, y: f64| {
            let (
                Some(sc),
                Some(gf),
                Some(tf),
                Some(m),
                Some(tc),
                Some(ty),
                Some(gs),
                Some(sn),
            ) = (
                sc_w.upgrade(),
                gf_w.upgrade(),
                tf_w.upgrade(),
                m_w.upgrade(),
                tc_w.upgrade(),
                ty_w.upgrade(),
                gs_w.upgrade(),
                sn_w.upgrade(),
            )
            else {
                return;
            };
            let Some(payload) = dnd::active_drag() else {
                return;
            };
            let snap = ensure_side_snapshot(
                &sn,
                &gs,
                &sc,
                &gf,
                m.is_grouped_mode(),
                m.is_type_mode(),
                &tc,
                &ty,
            );
            let key = resolve_side_key(&snap, &payload, x, y);
            if gs.borrow().as_ref().is_some_and(|(cur, _)| *cur == key) {
                return;
            }
            clear_side_ghost(&gs);
            if let Some(widget) =
                mount_side_ghost(&snap, &key, &payload, &gf, &tf)
            {
                gs.replace(Some((key, widget.downgrade())));
            }
        })
    };
    let ug_e = Rc::clone(&update_ghost);
    target.connect_enter(move |_, x, y| {
        ug_e(x, y);
        relm4::gtk::gdk::DragAction::COPY
    });
    let ug_m = Rc::clone(&update_ghost);
    target.connect_motion(move |_, x, y| {
        ug_m(x, y);
        relm4::gtk::gdk::DragAction::COPY
    });
    let (gs_lv, sn_lv) = (Rc::downgrade(ghost_slot), Rc::downgrade(snap_slot));
    target.connect_leave(move |_| {
        if let Some(gs) = gs_lv.upgrade() {
            clear_side_ghost(&gs);
        }
        if let Some(sn) = sn_lv.upgrade() {
            sn.borrow_mut().take();
        }
    });
    let (sc_d, gf_d, m_d, tc_d, ty_d, gs_d, sn_d, tx_d) = (
        tags_scroll.downgrade(),
        grouped_frames.downgrade(),
        modes.downgrade(),
        Rc::downgrade(tag_chips),
        Rc::downgrade(type_chips),
        Rc::downgrade(ghost_slot),
        Rc::downgrade(snap_slot),
        shell.tx.clone(),
    );
    target.connect_drop(move |_, _, x, y| {
        let (
            Some(sc),
            Some(gf),
            Some(m),
            Some(tc),
            Some(ty),
            Some(gs),
            Some(sn),
        ) = (
            sc_d.upgrade(),
            gf_d.upgrade(),
            m_d.upgrade(),
            tc_d.upgrade(),
            ty_d.upgrade(),
            gs_d.upgrade(),
            sn_d.upgrade(),
        )
        else {
            return false;
        };
        let Some(payload) = dnd::active_drag() else {
            clear_side_ghost(&gs);
            sn.borrow_mut().take();
            return false;
        };
        if inspector_payload_untaggable(&payload) != Some(true) {
            clear_side_ghost(&gs);
            sn.borrow_mut().take();
            return false;
        }
        let zone = {
            let snap = ensure_side_snapshot(
                &sn,
                &gs,
                &sc,
                &gf,
                m.is_grouped_mode(),
                m.is_type_mode(),
                &tc,
                &ty,
            );
            let key = resolve_side_key(&snap, &payload, x, y);
            drop_zone_for_key(&snap, key)
        };
        clear_side_ghost(&gs);
        sn.borrow_mut().take();
        tx_d.emit(Msg::Dropped(payload, zone));
        true
    });
    tags_scroll.add_controller(target);
}

impl Side {
    pub fn new(
        shell: &UiShell,
        catalog: Rc<dyn TagCatalog>,
        completer: Rc<dyn QueryCompleter>,
    ) -> Self {
        let tx = &shell.tx;
        let attached = chip_wrap();
        attached.set_margin_top(6);
        let selected_tag_heading = gtk::Label::new(None);
        selected_tag_heading.set_widget_name("selected-tags-heading");
        selected_tag_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        selected_tag_heading.set_halign(gtk::Align::Start);
        selected_tag_heading.set_xalign(0.0);
        selected_tag_heading.set_hexpand(true);
        let can_edit_heading = Rc::new(Cell::new(false));
        let selected_tag_section = gtk::Expander::new(None);
        selected_tag_section.set_widget_name("selected-tags-expander");
        selected_tag_section.set_label_widget(Some(&selected_tag_heading));
        selected_tag_section.set_expanded(true);
        selected_tag_section.set_child(Some(&attached));
        let create_attach = AddButton::new(
            "side-add-attach",
            "選択アイテムへ付与",
            SideAddKind::Attach,
            tx,
        );
        let selected_tag_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        selected_tag_box.set_widget_name("selected-tags-frame");
        selected_tag_box.add_css_class("selected-tags-frame");
        selected_tag_box.set_visible(false);
        selected_tag_box.append(&create_attach.button);
        selected_tag_box.append(&selected_tag_section);
        dnd::drop_target(&selected_tag_box, tx, || Zone::SideSelected);

        let attached_toggle_btn = gtk::Button::new();
        attached_toggle_btn.set_widget_name("selected-tags-toggle");
        attached_toggle_btn.add_css_class("selected-tags-toggle");
        attached_toggle_btn.set_halign(gtk::Align::Center);
        attached_toggle_btn.set_valign(gtk::Align::End);
        attached_toggle_btn.set_visible(false);

        let selected_tag_overlay = gtk::Overlay::new();
        selected_tag_overlay.set_visible(false);
        selected_tag_overlay.set_child(Some(&selected_tag_box));
        selected_tag_overlay.add_overlay(&attached_toggle_btn);
        selected_tag_overlay.set_measure_overlay(&attached_toggle_btn, false);

        let cut_types_flow = chip_wrap();
        let cut_heading =
            gtk::Label::new(Some("切り取り (ドラッグ / クリックで使用)"));
        cut_heading.add_css_class("stage-section-label");
        cut_heading.set_halign(gtk::Align::Start);
        let cut_type_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        cut_type_box.set_widget_name("cut-types-frame");
        cut_type_box.add_css_class("cut-types-frame");
        cut_type_box.set_visible(false);
        cut_type_box.append(&cut_heading);
        cut_type_box.append(&cut_types_flow);

        let tags = Listing::new(shell, TagList::User);
        let grouped_frames = gtk::Box::new(gtk::Orientation::Vertical, 6);
        grouped_frames.set_widget_name("side-grouped-frames");
        let grouped_types_flow = chip_wrap();
        grouped_types_flow.set_widget_name("side-grouped-types");
        let grouped_more =
            crate::kit::button("さらに表示", tx, Msg::MoreTags(TagList::User));
        grouped_more.set_halign(gtk::Align::Start);
        grouped_more.set_visible(false);
        let grouped_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
        grouped_box.set_widget_name("side-grouped-box");
        grouped_box.append(&grouped_frames);
        grouped_box.append(&grouped_types_flow);
        grouped_box.append(&grouped_more);
        let finder = Finder::new(tx);
        let create_tag = AddButton::new(
            "side-add-tag",
            "新しいタグを作成",
            SideAddKind::CreateTag,
            tx,
        );
        let create_type = AddButton::new(
            "side-add-type",
            "新しい Type を作成",
            SideAddKind::CreateType,
            tx,
        );

        let query_chips = Rc::new(RefCell::new(QueryChipStates::default()));
        let tag_sel = Rc::new(RefCell::new(TagSelection::default()));
        let type_sel = Rc::new(RefCell::new(TypeSelection::default()));
        let tag_last_emitted: Rc<RefCell<Vec<TypedTag>>> = Rc::default();
        let type_last_emitted: Rc<RefCell<Vec<TagType>>> = Rc::default();
        let attached_keys = Rc::new(RefCell::new(Vec::new()));
        let tag_chips: Rc<RefCell<Vec<ChipEntry>>> = Rc::default();
        let type_chips: Rc<RefCell<Vec<TypeChipEntry>>> = Rc::default();

        let modes = SideModeController::new(ModeControllerInit {
            shell: shell.clone(),
            finder: finder.clone(),
            query_chips: query_chips.clone(),
            tag_sel: tag_sel.clone(),
            type_sel: type_sel.clone(),
            tag_last_emitted: tag_last_emitted.clone(),
            type_last_emitted: type_last_emitted.clone(),
            tag_chips: tag_chips.clone(),
            type_chips: type_chips.clone(),
        });
        {
            let can_edit_m = can_edit_heading.clone();
            let modes_m = modes.downgrade();
            context_menu(&selected_tag_heading, shell, move |panel, tx| {
                if !can_edit_m.get()
                    || modes_m
                        .upgrade()
                        .is_some_and(|m| m.is_preview_readonly())
                {
                    return None;
                }
                let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
                menu.append(&panel.button(
                    "編集",
                    tx,
                    Msg::StartFocusTitleEdit,
                ));
                Some(menu)
            });
        }

        let tag_ctrl = Rc::new(TagSelectionController {
            shell: shell.clone(),
            selection: tag_sel,
            anchor: Rc::default(),
            last_emitted: tag_last_emitted,
            chips: tag_chips,
            query_chips: query_chips.clone(),
            finder: finder.clone(),
            modes: modes.clone(),
        });
        let type_ctrl = Rc::new(TypeSelectionController {
            shell: shell.clone(),
            selection: type_sel,
            anchor: Rc::default(),
            last_emitted: type_last_emitted,
            chips: type_chips,
            query_chips: query_chips.clone(),
            finder: finder.clone(),
            modes: modes.clone(),
        });

        let trash = build_trash_button(tx);

        let filter_heading = gtk::Label::new(None);
        filter_heading.set_widget_name("side-filter-heading");
        filter_heading.add_css_class("filter-results-heading");
        filter_heading.set_halign(gtk::Align::Start);
        filter_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        filter_heading.set_visible(false);

        let header_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        header_spacer.set_hexpand(true);
        let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        header_row.append(modes.type_toggle());
        header_row.append(modes.click_button());
        header_row.append(modes.func_button());
        header_row.append(modes.random_button());
        header_row.append(modes.clear_button());
        header_row.append(&filter_heading);
        header_row.append(&header_spacer);
        header_row.append(&trash);

        let filter_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        filter_box.set_widget_name("side-filter-frame");
        let floating_editor_slot =
            gtk::Box::new(gtk::Orientation::Horizontal, 0);
        floating_editor_slot.set_widget_name("side-floating-tag-editor");
        floating_editor_slot.add_css_class("tag-chip");
        floating_editor_slot.add_css_class("tag-chip-editing");
        floating_editor_slot.set_halign(gtk::Align::Start);
        floating_editor_slot.set_visible(false);
        filter_box.append(&header_row);
        filter_box.append(&selected_tag_overlay);
        filter_box.append(&floating_editor_slot);
        filter_box.append(&create_tag.button);
        filter_box.append(&create_type.button);
        filter_box.append(&grouped_box);
        filter_box.append(&tags.flow);
        filter_box.append(&tags.more);

        let tags_scroll =
            page(&[cut_type_box.upcast_ref(), filter_box.upcast_ref()]);
        load_at_bottom(&tags_scroll, shell, TagList::Bottom);

        let tags_page = attach_rubberband(
            &tags_scroll,
            SideRubberband {
                modes: modes.downgrade(),
                tag_base: Rc::default(),
                type_base: Rc::default(),
                tag_ctrl: Rc::downgrade(&tag_ctrl),
                type_ctrl: Rc::downgrade(&type_ctrl),
            },
        );
        let tags_width = Rc::new(Cell::new(0));
        wire_wrap_compaction(&tags_scroll, &tag_ctrl.chips, &tags_width);
        let attached_collapse = Rc::new(AttachedCollapseState {
            tags_scroll: tags_scroll.clone(),
            selected_tag_box: selected_tag_box.clone(),
            selected_tag_section: selected_tag_section.clone(),
            create_attach_btn: create_attach.button.clone(),
            attached: attached.clone(),
            toggle_btn: attached_toggle_btn.clone(),
            expanded: Rc::new(Cell::new(false)),
        });
        let collapse_btn = Rc::downgrade(&attached_collapse);
        attached_toggle_btn.connect_clicked(move |_| {
            if let Some(collapse_btn) = collapse_btn.upgrade() {
                collapse_btn.expanded.set(!collapse_btn.expanded.get());
                collapse_btn.sync();
            }
        });
        let collapse_h = Rc::downgrade(&attached_collapse);
        tags_scroll.hadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                if let Some(collapse_h) = collapse_h.upgrade() {
                    collapse_h.sync();
                }
            },
        );
        let collapse_v = Rc::downgrade(&attached_collapse);
        tags_scroll.vadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                if let Some(collapse_v) = collapse_v.upgrade() {
                    collapse_v.sync();
                }
            },
        );
        let (sc_exp, ch_exp, lw_exp, collapse_exp) = (
            tags_scroll.downgrade(),
            Rc::downgrade(&tag_ctrl.chips),
            Rc::downgrade(&tags_width),
            Rc::downgrade(&attached_collapse),
        );
        selected_tag_section.connect_expanded_notify(move |section| {
            if section.is_expanded() {
                if let (Some(sc), Some(ch), Some(lw)) =
                    (sc_exp.upgrade(), ch_exp.upgrade(), lw_exp.upgrade())
                {
                    sync_wrap_compaction(&sc, &ch.borrow(), &lw, true);
                }
            }
            if let Some(collapse_exp) = collapse_exp.upgrade() {
                collapse_exp.sync();
            }
        });

        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 6);
        inspector.set_size_request(280, -1);
        inspector.set_margin_start(12);
        finder.root.set_margin_top(6);
        inspector.append(&finder.root);
        inspector.append(&tags_page);
        let side_ghost: Rc<SideGhostSlot> = Rc::default();
        let side_snap: Rc<RefCell<Option<SideDropSnapshot>>> = Rc::default();
        attach_side_scroll_drop(
            &tags_scroll,
            &grouped_frames,
            &tags.flow,
            &modes,
            &tag_ctrl.chips,
            &type_ctrl.chips,
            &side_ghost,
            &side_snap,
            shell,
        );
        let (insp_drag, modes_drag, ghost_drag, snap_drag) = (
            inspector.downgrade(),
            modes.downgrade(),
            side_ghost,
            side_snap,
        );
        dnd::on_active_drag_changed(move |payload| {
            let Some(insp) = insp_drag.upgrade() else {
                return false;
            };
            let Some(p) = payload else {
                insp.remove_css_class("fc-drop-forbidden");
                insp.remove_css_class("fc-drop-ready-untag");
                clear_side_ghost(&ghost_drag);
                snap_drag.borrow_mut().take();
                return true;
            };
            let readonly = modes_drag
                .upgrade()
                .is_some_and(|m| m.is_preview_readonly());
            if readonly || !dnd::is_focus_active() {
                insp.remove_css_class("fc-drop-forbidden");
                insp.remove_css_class("fc-drop-ready-untag");
                return true;
            }
            match inspector_payload_untaggable(p) {
                Some(true) => {
                    set_class(&insp, "fc-drop-ready-untag", true);
                    set_class(&insp, "fc-drop-forbidden", false);
                }
                Some(false) => {
                    set_class(&insp, "fc-drop-forbidden", true);
                    set_class(&insp, "fc-drop-ready-untag", false);
                }
                None => {
                    insp.remove_css_class("fc-drop-forbidden");
                    insp.remove_css_class("fc-drop-ready-untag");
                }
            }
            true
        });
        dnd::drop_target(&inspector, tx, || Zone::Side);

        let editing: Rc<RefCell<Option<TagInlineEditor>>> = Rc::default();
        let editing_type: Rc<RefCell<Option<TypeInlineEditor>>> = Rc::default();
        let unfocus = gtk::GestureClick::new();
        unfocus.set_button(0);
        unfocus.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (f_input, f_root, ed_click, ed_ty_click, panel_click) = (
            finder.input.entry.downgrade(),
            finder.root.downgrade(),
            editing.clone(),
            editing_type.clone(),
            shell.panel.clone(),
        );
        unfocus.connect_pressed(move |gesture, _, x, y| {
            let picked = gesture
                .widget()
                .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
            let active_ed = ed_click.borrow().clone();
            if let Some(ed) = active_ed {
                let inside_ed = picked.as_ref().is_some_and(|w| {
                    *w == *ed.root.upcast_ref::<gtk::Widget>()
                        || w.is_ancestor(&ed.root)
                        || panel_click.is_inside_card(w)
                });
                if !inside_ed {
                    ed.cancel();
                }
            }
            let active_ty = ed_ty_click.borrow().clone();
            if let Some(ed) = active_ty {
                let inside_ed = picked.as_ref().is_some_and(|w| {
                    *w == *ed.root.upcast_ref::<gtk::Widget>()
                        || w.is_ancestor(&ed.root)
                        || panel_click.is_inside_card(w)
                });
                if !inside_ed {
                    ed.cancel();
                }
            }
            let (Some(f_input), Some(f_root)) =
                (f_input.upgrade(), f_root.upgrade())
            else {
                return;
            };
            if !finder_has_focus(&f_input) {
                return;
            }
            if should_clear_finder_focus(picked.as_ref(), &f_input) {
                clear_window_focus(&f_root);
            }
        });
        inspector.add_controller(unfocus);

        Self {
            inspector,
            shell: shell.clone(),
            catalog,
            completer,
            modes,
            trash,
            cut_type_box,
            cut_types_flow,
            cut_types: RefCell::default(),
            next_cut_id: Cell::new(0),
            filter_box,
            filter_heading,
            selected_tag_overlay,
            selected_tag_box,
            selected_tag_section,
            selected_tag_heading,
            inspector_title: RefCell::default(),
            can_edit_heading,
            attached_collapse,
            attached_tick_pending: Rc::new(Cell::new(false)),
            attached,
            attached_chips: RefCell::default(),
            attached_keys,
            create_attach,
            attached_type_chips: RefCell::default(),
            finder,
            floating_editor_slot,
            editing,
            editing_type,
            create_tag,
            create_type,
            grouped_box,
            grouped_frames,
            grouped_types_flow,
            grouped_more,
            grouped_types: RefCell::default(),
            grouped_type_cursor: Cell::new(None),
            grouped_started: Cell::new(false),
            grouped_loaded_for: RefCell::default(),
            grouped_default_top: RefCell::default(),
            grouped_tag_chips: Rc::default(),
            grouped_type_chips: RefCell::default(),
            manual_expanded_types: Rc::default(),
            manual_collapsed_types: Rc::default(),
            tags,
            shown_attached: RefCell::default(),
            last_inspector: RefCell::default(),
            card_tag_area_active: Cell::new(false),
            epoch: Cell::new(0),
            tags_scroll,
            tags_width,
            query_chips,
            tag_ctrl,
            type_ctrl,
        }
    }
}

#[cfg(test)]
mod drop_hit_tests {
    use super::*;

    fn gb(idx: usize, ty: &str, x: f64, y: f64, w: f64, h: f64) -> GroupBound {
        GroupBound {
            group_idx: idx,
            tag_type: TagType::from(ty),
            x,
            y,
            w,
            h,
        }
    }

    #[test]
    fn grouped_drop_hits_inside_matching_frame_or_between_types() {
        let proj = TagType::from("project");
        let status = TagType::from("status");
        let frames = vec![
            (
                proj.clone(),
                gb(0, "project", 10.0, 20.0, 220.0, 60.0),
                vec![
                    gb(0, "project", 90.0, 30.0, 60.0, 24.0),
                    gb(1, "project", 160.0, 30.0, 60.0, 24.0),
                ],
            ),
            (
                status.clone(),
                gb(1, "status", 10.0, 90.0, 220.0, 60.0),
                vec![gb(0, "status", 90.0, 100.0, 60.0, 24.0)],
            ),
        ];

        // Inside matching Type frame -> TagInFrame at chip index.
        assert_eq!(
            hit_test_side_grouped_drop(&frames, Some(&proj), 95.0, 40.0),
            SideDropChoice::TagInFrame {
                frame_idx: 0,
                insert_before: 0,
            }
        );
        assert_eq!(
            hit_test_side_grouped_drop(&frames, Some(&proj), 210.0, 40.0),
            SideDropChoice::TagInFrame {
                frame_idx: 0,
                insert_before: 2,
            }
        );

        // Inside a DIFFERENT Type frame -> TypeBetween (reorders Type rank).
        assert_eq!(
            hit_test_side_grouped_drop(&frames, Some(&proj), 100.0, 110.0),
            SideDropChoice::TypeBetween(1)
        );
        assert_eq!(
            hit_test_side_grouped_drop(&frames, Some(&proj), 100.0, 140.0),
            SideDropChoice::TypeBetween(2)
        );

        // In gap between frames -> TypeBetween.
        assert_eq!(
            hit_test_side_grouped_drop(&frames, Some(&proj), 100.0, 85.0),
            SideDropChoice::TypeBetween(1)
        );
    }
}
