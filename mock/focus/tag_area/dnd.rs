use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::model::{
    cloud_font_size_px, hit_test_cloud_groups, hit_test_vertical_groups,
    FocusTagItem, FocusTagViewMode, GroupBound,
};
use super::{disable_label_hyphens, FocusTagAreaInner};
use crate::app::Msg;
use crate::domain::dnd::{Origin, Payload};
use crate::domain::tags::{format_tag_display, format_tag_label, is_editable};
use crate::kit::dnd;
use crate::kit::identicon::label_identicon_widget;
use crate::kit::style;
use crate::kit::tag_shape::{TagShape, TagShapeKind};
use crate::kit::wrap_box::WrapBox;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GhostZone {
    Main,
    Stowed,
}

fn tag_is_already_attached(inner: &FocusTagAreaInner, tag: &TypedTag) -> bool {
    inner.state.borrow().raw_tags.iter().any(|t| &t.tag == tag)
}

fn can_accept_external_tag(inner: &FocusTagAreaInner, tag: &TypedTag) -> bool {
    let st = inner.state.borrow();
    st.can_mutate
        && !st.readonly
        && is_editable(&tag.tag_type())
        && !st.raw_tags.iter().any(|t| &t.tag == tag)
}

fn first_payload_tag(payload: &Payload) -> Option<(TypedTag, Origin)> {
    match payload {
        Payload::Tag(t, o) => Some((t.clone(), *o)),
        Payload::Tags(ts, o) => ts.first().cloned().map(|t| (t, *o)),
        _ => None,
    }
}

fn ordered_group_types(bounds: &[GroupBound]) -> Vec<TagType> {
    bounds.iter().map(|b| b.tag_type.clone()).collect()
}

fn collect_group_bounds(
    inner: &FocusTagAreaInner,
    scroll: &gtk::ScrolledWindow,
    in_stowed: bool,
) -> Vec<GroupBound> {
    let Some(content) = scroll.child() else {
        return Vec::new();
    };
    let mut merged: std::collections::BTreeMap<
        usize,
        (TagType, f64, f64, f64, f64),
    > = std::collections::BTreeMap::new();
    let refs_b = inner.refs.borrow();
    let Some(refs) = refs_b.as_ref() else {
        return Vec::new();
    };
    for entry in refs.tag_widgets.borrow().iter() {
        if entry.in_stowed != in_stowed {
            continue;
        }
        let target_w: Option<gtk::Widget> = if entry.in_multi {
            entry
                .shape
                .upgrade()
                .map(|s| s.upcast())
                .or_else(|| entry.widget.upgrade().map(|w| w.upcast()))
        } else {
            entry.widget.upgrade().map(|w| w.upcast())
        };
        let Some(w) = target_w else {
            continue;
        };
        let Some(b) = w.compute_bounds(&content) else {
            continue;
        };
        let (x0, y0) = (f64::from(b.x()), f64::from(b.y()));
        let (x1, y1) = (x0 + f64::from(b.width()), y0 + f64::from(b.height()));
        let ty = entry.item.tag.tag_type();
        merged
            .entry(entry.group_idx)
            .and_modify(|(_, mx0, my0, mx1, my1)| {
                *mx0 = mx0.min(x0);
                *my0 = my0.min(y0);
                *mx1 = mx1.max(x1);
                *my1 = my1.max(y1);
            })
            .or_insert((ty, x0, y0, x1, y1));
    }
    merged
        .into_iter()
        .map(|(group_idx, (tag_type, x0, y0, x1, y1))| GroupBound {
            group_idx,
            tag_type,
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
        .collect()
}

pub(super) fn snapshot_drag_bounds(inner: &FocusTagAreaInner) {
    let (main_s, stowed_s) = {
        let refs_b = inner.refs.borrow();
        let Some(refs) = refs_b.as_ref() else {
            return;
        };
        let pair = (
            refs.main_scroll.borrow().as_ref().and_then(|w| w.upgrade()),
            refs.stowed_scroll
                .borrow()
                .as_ref()
                .and_then(|w| w.upgrade()),
        );
        pair
    };
    let main_b = main_s
        .as_ref()
        .map(|s| collect_group_bounds(inner, s, false))
        .unwrap_or_default();
    let stowed_b = stowed_s
        .as_ref()
        .map(|s| collect_group_bounds(inner, s, true))
        .unwrap_or_default();
    inner.drag_bounds_main.replace(main_b);
    inner.drag_bounds_stowed.replace(stowed_b);
}

pub(super) fn clear_ghost_preview(inner: &FocusTagAreaInner) {
    let prev = inner.active_ghost.borrow_mut().take();
    let Some((_, _, widgets)) = prev else {
        return;
    };
    for weak in widgets {
        let Some(w) = weak.upgrade() else {
            continue;
        };
        let Some(parent) = w.parent() else {
            continue;
        };
        if let Ok(bx) = parent.clone().downcast::<gtk::Box>() {
            bx.remove(&w);
        } else if parent.is::<WrapBox>() {
            w.unparent();
            parent.queue_resize();
        }
    }
}

pub(super) fn clear_drag_guides(inner: &FocusTagAreaInner) {
    clear_ghost_preview(inner);
    if let Some(body) = inner
        .card_body_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        body.remove_css_class("fc-drop-ready-attach");
        body.remove_css_class("fc-drop-forbidden");
    }
    if let Some(tab) = inner
        .collapsed_tab_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        tab.remove_css_class("fc-drop-ready-attach");
        tab.remove_css_class("fc-drop-forbidden");
    }
    if let Some(panel) =
        inner.panel_ref.borrow().as_ref().and_then(|w| w.upgrade())
    {
        panel.remove_css_class("fc-drop-forbidden");
    }
    if let Some(handle) = inner
        .resize_handle_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        handle.remove_css_class("fc-drop-forbidden");
    }
    if let Some(refs) = inner.refs.borrow().as_ref() {
        if let Some(s) =
            refs.main_scroll.borrow().as_ref().and_then(|w| w.upgrade())
        {
            s.remove_css_class("fc-drop-ready-attach");
            s.remove_css_class("fc-drop-ready-restore");
        }
        if let Some(b) =
            refs.stowed_bar.borrow().as_ref().and_then(|w| w.upgrade())
        {
            b.remove_css_class("fc-drop-ready-stow");
        }
        if let Some(d) = refs
            .stowed_drawer
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
        {
            d.remove_css_class("fc-drop-ready-stow");
        }
        for entry in refs.tag_widgets.borrow().iter() {
            if let Some(w) = entry.widget.upgrade() {
                w.remove_css_class("fc-drag-origin");
                w.remove_css_class("fc-row-type-peer");
                w.remove_css_class("fc-cloud-item-peer");
            }
            if entry.in_multi {
                if let Some(sh) = entry.shape.upgrade() {
                    sh.remove_css_class("fc-drag-origin");
                    sh.remove_css_class("fc-row-type-peer");
                }
            }
        }
    }
    inner.drag_bounds_main.borrow_mut().clear();
    inner.drag_bounds_stowed.borrow_mut().clear();
}

pub(super) fn apply_drag_guides(inner: &FocusTagAreaInner, payload: &Payload) {
    clear_drag_guides(inner);
    if !inner.root.is_visible() {
        return;
    }
    let Some((tag, origin)) = first_payload_tag(payload) else {
        return;
    };
    let can_mut = {
        let st = inner.state.borrow();
        st.can_mutate && !st.readonly
    };
    if !can_mut {
        return;
    }
    snapshot_drag_bounds(inner);
    if origin != Origin::Inspector {
        if !is_editable(&tag.tag_type()) || tag_is_already_attached(inner, &tag)
        {
            mark_card_and_panel_forbidden(inner);
        } else {
            mark_ready_attach(inner);
        }
        return;
    }
    let ty_name = tag.tag_type().to_string();
    let in_stowed = inner.state.borrow().is_stowed(&ty_name);
    let view_mode = inner.state.borrow().view_mode;
    let refs_b = inner.refs.borrow();
    let Some(refs) = refs_b.as_ref() else {
        return;
    };
    for entry in refs.tag_widgets.borrow().iter() {
        if entry.item.tag_type != ty_name {
            continue;
        }
        let target_w: Option<gtk::Widget> = if entry.in_multi {
            entry
                .shape
                .upgrade()
                .map(|s| s.upcast())
                .or_else(|| entry.widget.upgrade().map(|w| w.upcast()))
        } else {
            entry.widget.upgrade().map(|w| w.upcast())
        };
        let Some(w) = target_w else {
            continue;
        };
        if entry.in_stowed == in_stowed {
            w.add_css_class("fc-drag-origin");
            w.add_css_class(if view_mode == FocusTagViewMode::TagCloud {
                "fc-cloud-item-peer"
            } else {
                "fc-row-type-peer"
            });
            if entry.in_multi {
                if let Some(sh) = entry.shape.upgrade() {
                    sh.add_css_class("fc-drag-origin");
                    sh.add_css_class("fc-row-type-peer");
                }
            }
        }
    }
    if in_stowed {
        if let Some(s) =
            refs.main_scroll.borrow().as_ref().and_then(|w| w.upgrade())
        {
            s.add_css_class("fc-drop-ready-restore");
        }
    } else {
        if let Some(b) =
            refs.stowed_bar.borrow().as_ref().and_then(|w| w.upgrade())
        {
            b.add_css_class("fc-drop-ready-stow");
        }
        if let Some(d) = refs
            .stowed_drawer
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
        {
            d.add_css_class("fc-drop-ready-stow");
        }
    }
}

fn mark_card_and_panel_forbidden(inner: &FocusTagAreaInner) {
    if let Some(body) = inner
        .card_body_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        body.add_css_class("fc-drop-forbidden");
    }
    if let Some(tab) = inner
        .collapsed_tab_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        tab.add_css_class("fc-drop-forbidden");
    }
    if let Some(panel) =
        inner.panel_ref.borrow().as_ref().and_then(|w| w.upgrade())
    {
        panel.add_css_class("fc-drop-forbidden");
    }
    if let Some(handle) = inner
        .resize_handle_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        handle.add_css_class("fc-drop-forbidden");
    }
}

fn mark_ready_attach(inner: &FocusTagAreaInner) {
    if let Some(body) = inner
        .card_body_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        body.add_css_class("fc-drop-ready-attach");
    }
    if let Some(tab) = inner
        .collapsed_tab_ref
        .borrow()
        .as_ref()
        .and_then(|w| w.upgrade())
    {
        tab.add_css_class("fc-drop-ready-attach");
    }
    if let Some(refs) = inner.refs.borrow().as_ref() {
        if let Some(s) =
            refs.main_scroll.borrow().as_ref().and_then(|w| w.upgrade())
        {
            s.add_css_class("fc-drop-ready-attach");
        }
    }
}

fn build_ghost_row(
    item: &FocusTagItem,
    mode: FocusTagViewMode,
    is_cont: bool,
    type_col_w: i32,
    cloud_sz: f64,
    cloud_t: f64,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.set_widget_name("fc-drop-ghost");
    row.add_css_class("fc-drop-ghost");
    row.set_can_target(false);
    let pal = style::tag_palette();
    match mode {
        FocusTagViewMode::TagCloud => {
            row.add_css_class("fc-cloud-item");
            let base_h = (cloud_sz * 1.9).clamp(20.0, 34.0);
            let sh = TagShape::new(TagShapeKind::Tag, base_h);
            sh.set_style(pal.ghost());
            let _ = cloud_t;
            let ty = gtk::Label::new(Some(&item.tag_type));
            ty.add_css_class("tag-shape-type");
            sh.set_type_child(Some(&ty));
            if item.tag_type == "file_id" {
                sh.set_label_child(Some(&label_identicon_widget(&item.label)));
            } else {
                let lbl = gtk::Label::new(Some(&item.display_label));
                lbl.add_css_class("tag-shape-label");
                sh.set_label_child(Some(&lbl));
            }
            row.append(&sh);
        }
        FocusTagViewMode::TagList => {
            row.add_css_class("fc-list-row");
            if is_cont {
                row.add_css_class("fc-list-row-cont");
            }
            row.set_hexpand(true);
            let sh = TagShape::new(TagShapeKind::Tag, 25.0);
            sh.add_css_class("tag-shape-md");
            sh.set_style(pal.ghost());
            sh.set_type_min_width(type_col_w);
            sh.set_type_align(gtk::Align::Start);
            sh.set_hexpand(true);
            sh.set_halign(gtk::Align::Fill);
            let ty_text = if is_cont { "" } else { item.tag_type.as_str() };
            let ty_lbl = gtk::Label::new(Some(ty_text));
            ty_lbl.add_css_class("fc-row-type-col");
            ty_lbl.add_css_class("tag-shape-type");
            ty_lbl.set_xalign(0.0);
            ty_lbl.set_halign(gtk::Align::Fill);
            disable_label_hyphens(&ty_lbl);
            ty_lbl.set_wrap(true);
            ty_lbl.set_wrap_mode(pango::WrapMode::WordChar);
            ty_lbl.set_max_width_chars(1);
            sh.set_type_child(Some(&ty_lbl));
            if item.tag_type == "file_id" {
                sh.set_label_child(Some(&label_identicon_widget(&item.label)));
            } else {
                let lbl = gtk::Label::new(Some(&item.display_label));
                lbl.add_css_class("fc-row-label-col");
                lbl.add_css_class("tag-shape-label");
                lbl.set_hexpand(true);
                disable_label_hyphens(&lbl);
                lbl.set_wrap(true);
                lbl.set_wrap_mode(pango::WrapMode::WordChar);
                lbl.set_xalign(0.0);
                sh.set_label_child(Some(&lbl));
            }
            row.append(&sh);
        }
        FocusTagViewMode::LabelList => {
            row.add_css_class("fc-list-row");
            if is_cont {
                row.add_css_class("fc-list-row-cont");
            }
            row.set_hexpand(true);
            let sh = TagShape::new(TagShapeKind::Label, 25.0);
            sh.add_css_class("tag-shape-md");
            sh.set_style(pal.ghost());
            sh.set_hexpand(true);
            sh.set_halign(gtk::Align::Fill);
            if item.tag_type == "file_id" {
                sh.set_single_child(Some(&label_identicon_widget(&item.label)));
            } else {
                let lbl = gtk::Label::new(Some(&item.display_label));
                lbl.add_css_class("fc-row-label-col");
                lbl.add_css_class("tag-shape-label");
                lbl.set_hexpand(true);
                disable_label_hyphens(&lbl);
                lbl.set_wrap(true);
                lbl.set_wrap_mode(pango::WrapMode::WordChar);
                lbl.set_xalign(0.0);
                sh.set_single_child(Some(&lbl));
            }
            row.append(&sh);
        }
    }
    row
}

fn build_multi_label_ghost_row(
    items: &[FocusTagItem],
    type_col_w: i32,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.set_widget_name("fc-drop-ghost");
    row.add_css_class("fc-drop-ghost");
    row.add_css_class("fc-list-row");
    row.set_can_target(false);
    row.set_hexpand(true);
    let pal = style::tag_palette();
    let sh = TagShape::new(TagShapeKind::MultiLabelTag, 25.0);
    sh.add_css_class("tag-shape-md");
    sh.set_style(pal.ghost());
    sh.set_type_min_width(type_col_w);
    sh.set_type_align(gtk::Align::Start);
    sh.set_hexpand(true);
    sh.set_halign(gtk::Align::Fill);
    let ty_lbl = gtk::Label::new(Some(items[0].tag_type.as_str()));
    ty_lbl.add_css_class("fc-row-type-col");
    ty_lbl.add_css_class("tag-shape-type");
    ty_lbl.set_xalign(0.0);
    ty_lbl.set_halign(gtk::Align::Fill);
    disable_label_hyphens(&ty_lbl);
    ty_lbl.set_wrap(true);
    ty_lbl.set_wrap_mode(pango::WrapMode::WordChar);
    ty_lbl.set_max_width_chars(1);
    sh.set_type_child(Some(&ty_lbl));
    let mut label_widgets: Vec<gtk::Widget> = Vec::with_capacity(items.len());
    for item in items {
        let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        slot.add_css_class("fc-multi-label-slot");
        slot.set_hexpand(true);
        slot.set_vexpand(true);
        slot.set_valign(gtk::Align::Fill);
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        inner.set_valign(gtk::Align::Center);
        inner.set_hexpand(true);
        if item.tag_type == "file_id" {
            inner.append(&label_identicon_widget(&item.label));
        } else {
            let lbl = gtk::Label::new(Some(&item.display_label));
            lbl.add_css_class("fc-row-label-col");
            lbl.add_css_class("tag-shape-label");
            lbl.set_hexpand(true);
            disable_label_hyphens(&lbl);
            lbl.set_wrap(true);
            lbl.set_wrap_mode(pango::WrapMode::WordChar);
            lbl.set_xalign(0.0);
            inner.append(&lbl);
        }
        slot.append(&inner);
        label_widgets.push(slot.upcast());
    }
    sh.set_label_children(label_widgets);
    row.append(&sh);
    row
}

fn update_ghost_preview(
    inner: &FocusTagAreaInner,
    zone: GhostZone,
    scroll: &gtk::ScrolledWindow,
    x: f64,
    y: f64,
) {
    let Some(payload) = dnd::active_drag() else {
        return;
    };
    let Some((drag_tag, origin)) = first_payload_tag(&payload) else {
        return;
    };
    if origin != Origin::Inspector && !can_accept_external_tag(inner, &drag_tag)
    {
        clear_ghost_preview(inner);
        return;
    }
    let in_stowed = zone == GhostZone::Stowed;
    let content_y = y + scroll.vadjustment().value();
    let view_mode = inner.state.borrow().view_mode;
    let insert_before = {
        let bounds = if in_stowed {
            inner.drag_bounds_stowed.borrow()
        } else {
            inner.drag_bounds_main.borrow()
        };
        if view_mode == FocusTagViewMode::TagCloud {
            hit_test_cloud_groups(&bounds, x, content_y)
        } else {
            hit_test_vertical_groups(&bounds, content_y)
        }
    };
    if inner
        .active_ghost
        .borrow()
        .as_ref()
        .is_some_and(|(z, idx, _)| *z == zone && *idx == insert_before)
    {
        return;
    }
    clear_ghost_preview(inner);
    let refs_b = inner.refs.borrow();
    let Some(refs) = refs_b.as_ref() else {
        return;
    };
    let container_opt = if in_stowed {
        refs.stowed_container
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
    } else {
        refs.main_container
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
    };
    let Some(container) = container_opt else {
        return;
    };
    let type_col_w = if in_stowed {
        refs.stowed_type_col_w.get()
    } else {
        refs.main_type_col_w.get()
    };
    let ghost_items: Vec<FocusTagItem> = {
        let st = inner.state.borrow();
        let ty = drag_tag.tag_type().to_string();
        if origin != Origin::Inspector {
            vec![FocusTagItem::from_typed_tag(drag_tag.clone(), 1, 1)]
        } else {
            let found: Vec<FocusTagItem> = st
                .raw_tags
                .iter()
                .filter(|t| t.tag_type == ty)
                .cloned()
                .collect();
            if found.is_empty() {
                vec![FocusTagItem::from_typed_tag(drag_tag.clone(), 1, 1)]
            } else {
                found
            }
        }
    };
    let rank = inner.catalog.type_rank(&drag_tag.tag_type());
    let (min_r, max_r) = {
        let st = inner.state.borrow();
        let mut mn = rank;
        let mut mx = rank;
        for t in &st.raw_tags {
            let r = inner.catalog.type_rank(&t.tag.tag_type());
            mn = mn.min(r);
            mx = mx.max(r);
        }
        (mn, mx)
    };
    let cloud_sz = cloud_font_size_px(rank, min_r, max_r);
    let cloud_t = if max_r > min_r {
        ((rank - min_r) as f64 / (max_r - min_r) as f64).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let anchor: Option<gtk::Widget> = refs
        .tag_widgets
        .borrow()
        .iter()
        .find(|e| e.in_stowed == in_stowed && e.group_idx == insert_before)
        .and_then(|e| {
            if e.in_multi {
                e.shape.upgrade().and_then(|sh| sh.parent())
            } else {
                e.widget.upgrade().map(|w| w.upcast())
            }
        });
    let mut created = Vec::new();
    if let Ok(list_box) = container.clone().downcast::<gtk::Box>() {
        let mut prev = anchor.as_ref().and_then(|w| w.prev_sibling());
        if view_mode == FocusTagViewMode::TagList && ghost_items.len() >= 2 {
            let g = build_multi_label_ghost_row(&ghost_items, type_col_w);
            if anchor.is_some() {
                list_box.insert_child_after(&g, prev.as_ref());
            } else {
                list_box.append(&g);
            }
            created.push(g.upcast::<gtk::Widget>().downgrade());
        } else {
            for (idx, item) in ghost_items.iter().enumerate() {
                let g = build_ghost_row(
                    item,
                    view_mode,
                    idx > 0,
                    type_col_w,
                    cloud_sz,
                    cloud_t,
                );
                if anchor.is_some() {
                    list_box.insert_child_after(&g, prev.as_ref());
                } else {
                    list_box.append(&g);
                }
                prev = Some(g.clone().upcast());
                created.push(g.upcast::<gtk::Widget>().downgrade());
            }
        }
    } else if let Ok(wrap) = container.downcast::<WrapBox>() {
        let anchor_ref = anchor.as_ref().map(|w| w.upcast_ref::<gtk::Widget>());
        for item in &ghost_items {
            let g =
                build_ghost_row(item, view_mode, false, 40, cloud_sz, cloud_t);
            if anchor_ref.is_some() {
                g.insert_before(&wrap, anchor_ref);
            } else {
                wrap.append(&g);
            }
            created.push(g.upcast::<gtk::Widget>().downgrade());
        }
        wrap.queue_resize();
    }
    inner
        .active_ghost
        .replace(Some((zone, insert_before, created)));
}

fn payload_type() -> glib::Type {
    thread_local! {
        static PAYLOAD_TYPE: std::cell::Cell<Option<glib::Type>> =
            const { std::cell::Cell::new(None) };
    }
    PAYLOAD_TYPE.with(|cell| {
        if let Some(ty) = cell.get() {
            return ty;
        }
        let provider = dnd::provider(
            Payload::Type(TagType::from("_"), Origin::Library),
            &[],
        );
        let ty = *provider
            .formats()
            .types()
            .iter()
            .find(|t| t.name() == "SelectorPayload")
            .expect("SelectorPayload type must be registered");
        cell.set(Some(ty));
        ty
    })
}

fn extract_payload(value: &glib::Value) -> Option<Payload> {
    let provider_ty = payload_type();
    if value.type_() != provider_ty {
        return None;
    }
    // Extract active drag payload stored synchronously by kit::dnd.
    dnd::active_drag()
}

pub(super) fn attach_tag_drag_source(
    row: &gtk::Box,
    item: &FocusTagItem,
    label_only: bool,
    inner: &Rc<FocusTagAreaInner>,
) {
    let tag = item.tag.clone();
    let badge_text = if label_only {
        format_tag_label(&tag)
    } else {
        format_tag_display(&tag)
    };
    let editing = inner.editing_key.clone();
    let key = item.key();
    let ro_check = Rc::downgrade(inner);
    dnd::drag_source(row, move |_| {
        if editing.borrow().as_deref() == Some(key.as_str()) {
            return None;
        }
        if ro_check
            .upgrade()
            .is_some_and(|i| i.state.borrow().readonly)
        {
            return None;
        }
        Some((
            badge_text.clone(),
            dnd::provider(Payload::Tag(tag.clone(), Origin::Inspector), &[]),
        ))
    });
}

pub(super) fn attach_main_drop(
    scroll: &gtk::ScrolledWindow,
    inner: &Rc<FocusTagAreaInner>,
) {
    let target = gtk::DropTarget::new(payload_type(), gdk::DragAction::COPY);
    let i_acc = Rc::downgrade(inner);
    target.connect_accept(move |_, _| {
        let Some(inner) = i_acc.upgrade() else {
            return false;
        };
        let Some(payload) = dnd::active_drag() else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        if origin == Origin::Inspector {
            let st = inner.state.borrow();
            return st.can_mutate && !st.readonly;
        }
        can_accept_external_tag(&inner, &tag)
    });
    let (i_ent, s_ent) = (Rc::downgrade(inner), scroll.downgrade());
    target.connect_enter(move |_, x, y| {
        if let (Some(inner), Some(s)) = (i_ent.upgrade(), s_ent.upgrade()) {
            update_ghost_preview(&inner, GhostZone::Main, &s, x, y);
        }
        gdk::DragAction::COPY
    });
    let (i_mot, s_mot) = (Rc::downgrade(inner), scroll.downgrade());
    target.connect_motion(move |_, x, y| {
        if let (Some(inner), Some(s)) = (i_mot.upgrade(), s_mot.upgrade()) {
            update_ghost_preview(&inner, GhostZone::Main, &s, x, y);
        }
        gdk::DragAction::COPY
    });
    let i_lv = Rc::downgrade(inner);
    target.connect_leave(move |_| {
        if let Some(inner) = i_lv.upgrade() {
            clear_ghost_preview(&inner);
        }
    });
    let (i_dr, s_dr) = (Rc::downgrade(inner), scroll.downgrade());
    target.connect_drop(move |_, val, x, y| {
        let (Some(inner), Some(s)) = (i_dr.upgrade(), s_dr.upgrade()) else {
            return false;
        };
        let Some(payload) = extract_payload(val) else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        let content_y = y + s.vadjustment().value();
        let bounds = inner.drag_bounds_main.borrow().clone();
        let ordered = ordered_group_types(&bounds);
        let mode = inner.state.borrow().view_mode;
        let idx = if mode == FocusTagViewMode::TagCloud {
            hit_test_cloud_groups(&bounds, x, content_y)
        } else {
            hit_test_vertical_groups(&bounds, content_y)
        };
        clear_ghost_preview(&inner);
        if origin == Origin::Inspector {
            let ty = tag.tag_type();
            if inner.state.borrow().is_stowed(ty.as_str()) {
                inner.shell.tx.emit(Msg::RestoreFocusType {
                    tag_type: ty,
                    ordered_types: ordered,
                    insert_before: Some(idx),
                });
            } else {
                inner.shell.tx.emit(Msg::ReorderFocusTypeRanks {
                    ordered_types: ordered,
                    moving_type: ty,
                    insert_before: idx,
                });
            }
            return true;
        }
        if !can_accept_external_tag(&inner, &tag) {
            return false;
        }
        inner.shell.tx.emit(Msg::AttachTagWithRank {
            tag,
            ordered_types: ordered,
            insert_before: Some(idx),
            stow: false,
        });
        true
    });
    scroll.add_controller(target);
}

pub(super) fn attach_stowed_scroll_drop(
    scroll: &gtk::ScrolledWindow,
    inner: &Rc<FocusTagAreaInner>,
) {
    let target = gtk::DropTarget::new(payload_type(), gdk::DragAction::COPY);
    let i_acc = Rc::downgrade(inner);
    target.connect_accept(move |_, _| {
        let Some(inner) = i_acc.upgrade() else {
            return false;
        };
        let Some(payload) = dnd::active_drag() else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        if origin == Origin::Inspector {
            let st = inner.state.borrow();
            return st.can_mutate && !st.readonly;
        }
        can_accept_external_tag(&inner, &tag)
    });
    let (i_ent, s_ent) = (Rc::downgrade(inner), scroll.downgrade());
    target.connect_enter(move |_, x, y| {
        if let (Some(inner), Some(s)) = (i_ent.upgrade(), s_ent.upgrade()) {
            update_ghost_preview(&inner, GhostZone::Stowed, &s, x, y);
        }
        gdk::DragAction::COPY
    });
    let (i_mot, s_mot) = (Rc::downgrade(inner), scroll.downgrade());
    target.connect_motion(move |_, x, y| {
        if let (Some(inner), Some(s)) = (i_mot.upgrade(), s_mot.upgrade()) {
            update_ghost_preview(&inner, GhostZone::Stowed, &s, x, y);
        }
        gdk::DragAction::COPY
    });
    let i_lv = Rc::downgrade(inner);
    target.connect_leave(move |_| {
        if let Some(inner) = i_lv.upgrade() {
            clear_ghost_preview(&inner);
        }
    });
    let (i_dr, s_dr) = (Rc::downgrade(inner), scroll.downgrade());
    target.connect_drop(move |_, val, x, y| {
        let (Some(inner), Some(s)) = (i_dr.upgrade(), s_dr.upgrade()) else {
            return false;
        };
        let Some(payload) = extract_payload(val) else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        let content_y = y + s.vadjustment().value();
        let bounds = inner.drag_bounds_stowed.borrow().clone();
        let ordered = ordered_group_types(&bounds);
        let mode = inner.state.borrow().view_mode;
        let idx = if mode == FocusTagViewMode::TagCloud {
            hit_test_cloud_groups(&bounds, x, content_y)
        } else {
            hit_test_vertical_groups(&bounds, content_y)
        };
        clear_ghost_preview(&inner);
        if origin == Origin::Inspector {
            let ty = tag.tag_type();
            if inner.state.borrow().is_stowed(ty.as_str()) {
                inner.shell.tx.emit(Msg::ReorderFocusTypeRanks {
                    ordered_types: ordered,
                    moving_type: ty,
                    insert_before: idx,
                });
            } else {
                inner.shell.tx.emit(Msg::StowFocusType(ty));
            }
            return true;
        }
        if !can_accept_external_tag(&inner, &tag) {
            return false;
        }
        inner.shell.tx.emit(Msg::AttachTagWithRank {
            tag,
            ordered_types: ordered,
            insert_before: Some(idx),
            stow: true,
        });
        true
    });
    scroll.add_controller(target);
}

pub(super) fn attach_stowed_bar_drop(
    bar: &gtk::Box,
    inner: &Rc<FocusTagAreaInner>,
) {
    let target = gtk::DropTarget::new(payload_type(), gdk::DragAction::COPY);
    let i_acc = Rc::downgrade(inner);
    target.connect_accept(move |_, _| {
        let Some(inner) = i_acc.upgrade() else {
            return false;
        };
        let Some(payload) = dnd::active_drag() else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        if origin == Origin::Inspector {
            let st = inner.state.borrow();
            return st.can_mutate
                && !st.readonly
                && !st.is_stowed(tag.tag_type().as_str());
        }
        can_accept_external_tag(&inner, &tag)
    });
    let i_dr = Rc::downgrade(inner);
    target.connect_drop(move |_, val, _, _| {
        let Some(inner) = i_dr.upgrade() else {
            return false;
        };
        let Some(payload) = extract_payload(val) else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        if origin == Origin::Inspector {
            inner.shell.tx.emit(Msg::StowFocusType(tag.tag_type()));
            return true;
        }
        if !can_accept_external_tag(&inner, &tag) {
            return false;
        }
        inner.shell.tx.emit(Msg::AttachTagWithRank {
            tag,
            ordered_types: Vec::new(),
            insert_before: None,
            stow: true,
        });
        true
    });
    bar.add_controller(target);
}

pub(super) fn attach_attach_drop(
    widget: &impl IsA<gtk::Widget>,
    inner: &Rc<FocusTagAreaInner>,
) {
    let target = gtk::DropTarget::new(payload_type(), gdk::DragAction::COPY);
    let i_acc = Rc::downgrade(inner);
    target.connect_accept(move |_, _| {
        let Some(inner) = i_acc.upgrade() else {
            return false;
        };
        let Some(payload) = dnd::active_drag() else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        origin != Origin::Inspector && can_accept_external_tag(&inner, &tag)
    });
    let i_dr = Rc::downgrade(inner);
    target.connect_drop(move |_, val, _, _| {
        let Some(inner) = i_dr.upgrade() else {
            return false;
        };
        let Some(payload) = extract_payload(val) else {
            return false;
        };
        let Some((tag, origin)) = first_payload_tag(&payload) else {
            return false;
        };
        if origin == Origin::Inspector || !can_accept_external_tag(&inner, &tag)
        {
            return false;
        }
        inner.shell.tx.emit(Msg::AttachTagWithRank {
            tag,
            ordered_types: Vec::new(),
            insert_before: None,
            stow: false,
        });
        true
    });
    widget.add_controller(target);
}

pub(super) fn register_drag_listener(inner: &Rc<FocusTagAreaInner>) {
    let weak = Rc::downgrade(inner);
    dnd::on_active_drag_changed(move |payload| {
        let Some(inner) = weak.upgrade() else {
            return false;
        };
        match payload {
            Some(p) => apply_drag_guides(&inner, p),
            None => clear_drag_guides(&inner),
        }
        true
    });
}
