//! Parametric ticket-and-perforation shape widget matching
//! `resource/selector_typed_tag_shape.svg`.
//!
//! Zero dependency on `app`, `domain`, or `ttfm` so it compiles identically in
//! `mock`, `mock_test`, and standalone showcase examples.

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI};

use relm4::gtk;
use relm4::gtk::cairo;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::graphene;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;

/// Reference height of the master shapes in `selector_typed_tag_shape.svg`.
pub const REF_HEIGHT: f64 = 40.0;
/// Minimum reference height accepted to prevent degenerate arc radii.
pub const MIN_BASE_HEIGHT: f64 = 16.0;
/// Fixed inset reserved on all four sides so strokes never shift layout.
pub const STROKE_INSET: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TagShapeKind {
    #[default]
    Tag,
    Type,
    Label,
    /// Unified 1-Type chip branching into multiple stacked Label tabs.
    MultiLabelTag,
    /// Unified TTFM nest (`&:`) chain ending with a rounded Label cap.
    ChainTag,
    /// Unified TTFM nest (`&:`) chain ending with a right half-perforation.
    ChainType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StrokeDash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    pub color: gdk::RGBA,
    pub width: f64,
    pub dash: StrokeDash,
    pub stroke_outer: bool,
    pub stroke_holes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HoverHighlight {
    #[default]
    Whole,
    SplitHalves,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HoverState {
    #[default]
    None,
    Whole,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HalfEditMode {
    #[default]
    None,
    EditType,
    EditLabel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagShapeStyle {
    pub fill: gdk::RGBA,
    pub hover_fill: gdk::RGBA,
    pub half_hover_tint: Option<gdk::RGBA>,
    pub stroke: Option<StrokeStyle>,
    pub hover_mode: HoverHighlight,
    pub edit_mode: HalfEditMode,
    pub edit_stroke: Option<StrokeStyle>,
}

impl TagShapeStyle {
    pub fn with_half_edit(
        mut self,
        mode: HalfEditMode,
        stroke: StrokeStyle,
    ) -> Self {
        self.edit_mode = mode;
        self.edit_stroke = Some(stroke);
        self
    }
}

impl Default for TagShapeStyle {
    fn default() -> Self {
        let palette = TagShapePalette::dark();
        palette.default_chip()
    }
}

/// Scaled metrics anchored to `base_height` (not allocation height).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagShapeMetrics {
    pub scale: f64,
    pub chamfer_dx: f64,
    pub chamfer_dy: f64,
    pub slot_cx_offset: f64,
    pub slot_w: f64,
    pub slot_h: f64,
    pub slot_r: f64,
    pub notch_r: f64,
    pub dot_r: f64,
    pub dot_pitch: f64,
    pub right_r: f64,
    pub pad_left_head: f64,
    pub pad_left_perf: f64,
    pub pad_split_half: f64,
    pub pad_right_perf: f64,
    pub pad_right_cap: f64,
    pub pad_v: f64,
}

impl TagShapeMetrics {
    pub fn for_base_height(base_height: f64) -> Self {
        let base_h = base_height.max(MIN_BASE_HEIGHT);
        let s = base_h / REF_HEIGHT;
        let slot_w = 5.0 * s;
        Self {
            scale: s,
            chamfer_dx: 14.0 * s,
            chamfer_dy: 13.0 * s,
            slot_cx_offset: 16.0 * s,
            slot_w,
            slot_h: 10.0 * s,
            slot_r: slot_w * 0.5,
            notch_r: 7.0 * s,
            dot_r: 2.6 * s,
            dot_pitch: 10.0 * s,
            right_r: 8.0 * s,
            pad_left_head: 28.0 * s,
            pad_left_perf: 12.0 * s,
            pad_split_half: 12.0 * s,
            pad_right_perf: 12.0 * s,
            pad_right_cap: 9.5 * s,
            pad_v: (base_h * 0.12).max(2.0),
        }
    }
}

/// Complete resolved geometry for drawing a single `TagShape`.
#[derive(Clone, Debug, PartialEq)]
pub struct TagShapeGeom {
    pub kind: TagShapeKind,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub split_x: f64,
    pub split_xs: Vec<f64>,
    pub label_bands: Vec<(f64, f64)>,
    pub metrics: TagShapeMetrics,
    pub dot_ys: Vec<f64>,
    pub dot_r: f64,
    pub has_head_child: bool,
    pub has_split_child: bool,
}

fn multi_label_gap(m: &TagShapeMetrics) -> f64 {
    (3.0 * m.scale).clamp(2.0, 3.5)
}

impl TagShapeGeom {
    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        kind: TagShapeKind,
        width: f64,
        height: f64,
        base_height: f64,
        requested_split_x: f64,
        has_head_child: bool,
        has_split_child: bool,
    ) -> Self {
        let metrics = TagShapeMetrics::for_base_height(base_height);
        let x0 = STROKE_INSET;
        let y0 = STROKE_INSET;
        let x1 = (width - STROKE_INSET).max(x0 + 1.0);
        let y1 = (height - STROKE_INSET).max(y0 + 1.0);
        let min_split = x0 + metrics.chamfer_dx + metrics.notch_r;
        let max_split = (x1 - metrics.right_r - metrics.notch_r).max(min_split);
        let split_x = requested_split_x.clamp(min_split, max_split);
        let split_xs = if kind == TagShapeKind::Tag {
            vec![split_x]
        } else {
            Vec::new()
        };
        let dot_ys = compute_dot_ys(y0, y1, &metrics);
        let alloc_h = (y1 - y0).max(1.0);
        let ratio = (alloc_h / base_height.max(MIN_BASE_HEIGHT))
            .sqrt()
            .clamp(1.0, 1.35);
        let dot_r = metrics.dot_r * ratio;
        Self {
            kind,
            x0,
            y0,
            x1,
            y1,
            split_x,
            split_xs,
            label_bands: Vec::new(),
            metrics,
            dot_ys,
            dot_r,
            has_head_child,
            has_split_child,
        }
    }

    pub fn compute_multi_label(
        width: f64,
        height: f64,
        base_height: f64,
        requested_split_x: f64,
        bands: &[(f64, f64)],
        has_head_child: bool,
    ) -> Self {
        let metrics = TagShapeMetrics::for_base_height(base_height);
        let x0 = STROKE_INSET;
        let y0 = STROKE_INSET;
        let x1 = (width - STROKE_INSET).max(x0 + 1.0);
        let y1 = (height - STROKE_INSET).max(y0 + 1.0);
        let min_split = x0 + metrics.chamfer_dx + metrics.notch_r;
        let max_split = (x1 - metrics.right_r - metrics.notch_r).max(min_split);
        let split_x = requested_split_x.clamp(min_split, max_split);
        let mut label_bands = if bands.len() < 2 {
            vec![(y0, y1)]
        } else {
            bands
                .iter()
                .map(|&(b0, b1)| {
                    let c0 = b0.clamp(y0, y1 - 1.0);
                    let c1 = b1.clamp(c0 + 1.0, y1);
                    (c0, c1)
                })
                .collect()
        };
        if let Some(first) = label_bands.first_mut() {
            first.0 = y0;
        }
        if let Some(last) = label_bands.last_mut() {
            last.1 = y1;
        }
        let dot_ys = compute_dot_ys(y0, y1, &metrics);
        Self {
            kind: TagShapeKind::MultiLabelTag,
            x0,
            y0,
            x1,
            y1,
            split_x,
            split_xs: vec![split_x],
            label_bands,
            metrics,
            dot_ys,
            dot_r: metrics.dot_r,
            has_head_child,
            has_split_child: false,
        }
    }

    pub fn compute_chain(
        kind: TagShapeKind,
        width: f64,
        height: f64,
        base_height: f64,
        requested_splits: &[f64],
        has_head_child: bool,
    ) -> Self {
        let metrics = TagShapeMetrics::for_base_height(base_height);
        let x0 = STROKE_INSET;
        let y0 = STROKE_INSET;
        let x1 = (width - STROKE_INSET).max(x0 + 1.0);
        let y1 = (height - STROKE_INSET).max(y0 + 1.0);
        let min_split = x0 + metrics.chamfer_dx + metrics.notch_r;
        let right_margin = if kind == TagShapeKind::ChainType {
            metrics.notch_r
        } else {
            metrics.right_r
        };
        let max_split = (x1 - right_margin - metrics.notch_r).max(min_split);
        let split_xs: Vec<f64> = requested_splits
            .iter()
            .map(|sx| sx.clamp(min_split, max_split))
            .collect();
        let split_x = split_xs.first().copied().unwrap_or(min_split);
        let dot_ys = compute_dot_ys(y0, y1, &metrics);
        let alloc_h = (y1 - y0).max(1.0);
        let ratio = (alloc_h / base_height.max(MIN_BASE_HEIGHT))
            .sqrt()
            .clamp(1.0, 1.35);
        let dot_r = metrics.dot_r * ratio;
        Self {
            kind,
            x0,
            y0,
            x1,
            y1,
            split_x,
            split_xs,
            label_bands: Vec::new(),
            metrics,
            dot_ys,
            dot_r,
            has_head_child,
            has_split_child: false,
        }
    }
}

fn compute_dot_ys(y0: f64, y1: f64, m: &TagShapeMetrics) -> Vec<f64> {
    let cy = (y0 + y1) * 0.5;
    let mid_span = ((y1 - y0) - m.notch_r * 2.0).max(0.0);
    let half_gap = (mid_span * (5.0 / 26.0)).max(m.dot_pitch * 0.5);
    vec![cy - half_gap, cy + half_gap]
}

fn trace_left_chamfer(cr: &cairo::Context, g: &TagShapeGeom) {
    let m = &g.metrics;
    let cdy = m.chamfer_dy.min((g.y1 - g.y0) * 0.5);
    let cdx = m.chamfer_dx.min(g.x1 - g.x0);
    cr.line_to(g.x0 + cdx, g.y1);
    cr.line_to(g.x0, g.y1 - cdy);
    cr.line_to(g.x0, g.y0 + cdy);
    cr.close_path();
}

fn trace_right_cap(cr: &cairo::Context, g: &TagShapeGeom) {
    let rr = g
        .metrics
        .right_r
        .min((g.y1 - g.y0) * 0.5)
        .min((g.x1 - g.x0) * 0.5);
    cr.line_to(g.x1 - rr, g.y0);
    cr.arc(g.x1 - rr, g.y0 + rr, rr, 1.5 * PI, 2.0 * PI);
    cr.line_to(g.x1, g.y1 - rr);
    cr.arc(g.x1 - rr, g.y1 - rr, rr, 0.0, FRAC_PI_2);
}

fn trace_tag_outer(cr: &cairo::Context, g: &TagShapeGeom) {
    let m = &g.metrics;
    let nr = m.notch_r;
    let cdx = m.chamfer_dx.min(g.x1 - g.x0);
    let sx = g.split_x;
    cr.move_to(g.x0 + cdx, g.y0);
    cr.line_to(sx - nr, g.y0);
    cr.arc_negative(sx, g.y0, nr, PI, 0.0);
    trace_right_cap(cr, g);
    cr.line_to(sx + nr, g.y1);
    cr.arc_negative(sx, g.y1, nr, 2.0 * PI, PI);
    trace_left_chamfer(cr, g);
}

fn trace_right_perf(cr: &cairo::Context, g: &TagShapeGeom) {
    let nr = g.metrics.notch_r;
    let dr = g.dot_r;
    cr.line_to(g.x1 - nr, g.y0);
    cr.arc_negative(g.x1, g.y0, nr, PI, FRAC_PI_2);
    for &dy in &g.dot_ys {
        cr.line_to(g.x1, dy - dr);
        cr.arc_negative(g.x1, dy, dr, 1.5 * PI, FRAC_PI_2);
    }
    cr.line_to(g.x1, g.y1 - nr);
    cr.arc_negative(g.x1, g.y1, nr, 1.5 * PI, PI);
}

fn trace_left_perf(cr: &cairo::Context, g: &TagShapeGeom) {
    let nr = g.metrics.notch_r;
    let dr = g.dot_r;
    cr.line_to(g.x0 + nr, g.y1);
    cr.arc_negative(g.x0, g.y1, nr, 2.0 * PI, 1.5 * PI);
    for &dy in g.dot_ys.iter().rev() {
        cr.line_to(g.x0, dy + dr);
        cr.arc_negative(g.x0, dy, dr, FRAC_PI_2, -FRAC_PI_2);
    }
    cr.line_to(g.x0, g.y0 + nr);
    cr.arc_negative(g.x0, g.y0, nr, FRAC_PI_2, 0.0);
    cr.close_path();
}

fn trace_type_outer(cr: &cairo::Context, g: &TagShapeGeom) {
    let cdx = g.metrics.chamfer_dx.min(g.x1 - g.x0);
    cr.move_to(g.x0 + cdx, g.y0);
    trace_right_perf(cr, g);
    trace_left_chamfer(cr, g);
}

fn trace_label_outer(cr: &cairo::Context, g: &TagShapeGeom) {
    cr.move_to(g.x0 + g.metrics.notch_r, g.y0);
    trace_right_cap(cr, g);
    trace_left_perf(cr, g);
}

fn trace_chain_outer(cr: &cairo::Context, g: &TagShapeGeom, cap_right: bool) {
    let nr = g.metrics.notch_r;
    let cdx = g.metrics.chamfer_dx.min(g.x1 - g.x0);
    cr.move_to(g.x0 + cdx, g.y0);
    for &sx in &g.split_xs {
        cr.line_to(sx - nr, g.y0);
        cr.arc_negative(sx, g.y0, nr, PI, 0.0);
    }
    if cap_right {
        trace_right_cap(cr, g);
    } else {
        trace_right_perf(cr, g);
    }
    for &sx in g.split_xs.iter().rev() {
        cr.line_to(sx + nr, g.y1);
        cr.arc_negative(sx, g.y1, nr, 2.0 * PI, PI);
    }
    trace_left_chamfer(cr, g);
}

fn trace_multi_label_outer(cr: &cairo::Context, g: &TagShapeGeom) {
    if g.label_bands.len() < 2 {
        trace_tag_outer(cr, g);
        return;
    }
    let m = &g.metrics;
    let nr = m.notch_r;
    let cdx = m.chamfer_dx.min(g.x1 - g.x0);
    let sx = g.split_x;
    cr.move_to(g.x0 + cdx, g.y0);
    cr.line_to(sx - nr, g.y0);
    cr.arc_negative(sx, g.y0, nr, PI, 0.0);
    for (idx, &(by0, by1)) in g.label_bands.iter().enumerate() {
        let band_h = (by1 - by0).max(1.0);
        let rr = m
            .right_r
            .min(band_h * 0.5)
            .min((g.x1 - sx - nr).max(0.0) * 0.5);
        cr.line_to(g.x1 - rr, by0);
        cr.arc(g.x1 - rr, by0 + rr, rr, 1.5 * PI, 2.0 * PI);
        cr.line_to(g.x1, by1 - rr);
        cr.arc(g.x1 - rr, by1 - rr, rr, 0.0, FRAC_PI_2);
        if let Some(&(next_y0, next_y1)) = g.label_bands.get(idx + 1) {
            let y_mid = (by1 + next_y0) * 0.5;
            let half_gap = ((next_y0 - by1) * 0.5).max(0.5);
            let next_h = (next_y1 - next_y0).max(1.0);
            let max_r = (band_h * 0.48).min(next_h * 0.48).max(half_gap + 0.5);
            let eff_nr = nr.min(max_r);
            let ratio = (half_gap / eff_nr).clamp(0.0, 0.92);
            let theta = ratio.asin();
            let dx = eff_nr * theta.cos();
            cr.line_to(sx + dx, by1);
            cr.arc_negative(sx, y_mid, eff_nr, 2.0 * PI - theta, theta);
        } else {
            cr.line_to(sx + nr, g.y1);
            cr.arc_negative(sx, g.y1, nr, 2.0 * PI, PI);
            trace_left_chamfer(cr, g);
        }
    }
}

fn trace_outer(cr: &cairo::Context, g: &TagShapeGeom) {
    match g.kind {
        TagShapeKind::Tag => trace_tag_outer(cr, g),
        TagShapeKind::Type => trace_type_outer(cr, g),
        TagShapeKind::Label => trace_label_outer(cr, g),
        TagShapeKind::MultiLabelTag => trace_multi_label_outer(cr, g),
        TagShapeKind::ChainTag => trace_chain_outer(cr, g, true),
        TagShapeKind::ChainType => trace_chain_outer(cr, g, false),
    }
}

fn trace_slot_hole(cr: &cairo::Context, g: &TagShapeGeom) {
    let m = &g.metrics;
    let cx = g.x0 + m.slot_cx_offset;
    let cy = (g.y0 + g.y1) * 0.5;
    let half_span = (m.slot_h - m.slot_w).max(0.0) * 0.5;
    let top_cy = cy - half_span;
    let bot_cy = cy + half_span;
    cr.new_sub_path();
    cr.arc(cx, top_cy, m.slot_r, PI, 2.0 * PI);
    cr.arc(cx, bot_cy, m.slot_r, 0.0, PI);
    cr.close_path();
}

fn trace_split_dots_at(cr: &cairo::Context, g: &TagShapeGeom, sx: f64) {
    let dr = g.dot_r;
    for &dy in &g.dot_ys {
        cr.new_sub_path();
        cr.arc(sx, dy, dr, 0.0, 2.0 * PI);
        cr.close_path();
    }
}

fn trace_holes(cr: &cairo::Context, g: &TagShapeGeom) {
    match g.kind {
        TagShapeKind::Tag => {
            if !g.has_head_child {
                trace_slot_hole(cr, g);
            }
            if !g.has_split_child {
                trace_split_dots_at(cr, g, g.split_x);
            }
        }
        TagShapeKind::MultiLabelTag => {
            if !g.has_head_child {
                trace_slot_hole(cr, g);
            }
            let base_h = (g.metrics.scale * REF_HEIGHT).max(MIN_BASE_HEIGHT);
            let bands: Vec<(f64, f64)> = if g.label_bands.is_empty() {
                vec![(g.y0, g.y1)]
            } else {
                g.label_bands.clone()
            };
            for (by0, by1) in bands {
                let dots = compute_dot_ys(by0, by1, &g.metrics);
                let ratio =
                    ((by1 - by0).max(1.0) / base_h).sqrt().clamp(1.0, 1.35);
                let dr = g.metrics.dot_r * ratio;
                for dy in dots {
                    cr.new_sub_path();
                    cr.arc(g.split_x, dy, dr, 0.0, 2.0 * PI);
                    cr.close_path();
                }
            }
        }
        TagShapeKind::ChainTag | TagShapeKind::ChainType => {
            if !g.has_head_child {
                trace_slot_hole(cr, g);
            }
            for &sx in &g.split_xs {
                trace_split_dots_at(cr, g, sx);
            }
        }
        TagShapeKind::Type => {
            if !g.has_head_child {
                trace_slot_hole(cr, g);
            }
        }
        TagShapeKind::Label => {}
    }
}

fn set_rgba(cr: &cairo::Context, color: gdk::RGBA) {
    cr.set_source_rgba(
        f64::from(color.red()),
        f64::from(color.green()),
        f64::from(color.blue()),
        f64::from(color.alpha()),
    );
}

fn paint_half_hover(
    cr: &cairo::Context,
    g: &TagShapeGeom,
    style: &TagShapeStyle,
    hover: HoverState,
) {
    let Some(tint) = style.half_hover_tint else {
        return;
    };
    let (rx, rw) = match hover {
        HoverState::Left => (0.0, g.split_x),
        HoverState::Right => (g.split_x, (g.x1 + STROKE_INSET) - g.split_x),
        HoverState::None | HoverState::Whole => return,
    };
    // WidgetImpl::snapshot / Cairo draw callbacks cannot propagate Result.
    let _ = cr.save();
    cr.set_fill_rule(cairo::FillRule::EvenOdd);
    cr.new_path();
    trace_outer(cr, g);
    trace_holes(cr, g);
    cr.clip();
    cr.rectangle(rx, 0.0, rw.max(0.0), g.y1 + STROKE_INSET);
    set_rgba(cr, tint);
    // WidgetImpl::snapshot / Cairo draw callbacks cannot propagate Result.
    let _ = cr.fill();
    // WidgetImpl::snapshot / Cairo draw callbacks cannot propagate Result.
    let _ = cr.restore();
}

fn paint_stroke(cr: &cairo::Context, g: &TagShapeGeom, stroke: &StrokeStyle) {
    if stroke.width <= 0.0 {
        return;
    }
    set_rgba(cr, stroke.color);
    cr.set_line_join(cairo::LineJoin::Round);
    if stroke.stroke_outer {
        cr.new_path();
        trace_outer(cr, g);
        cr.set_line_width(stroke.width);
        match stroke.dash {
            StrokeDash::Solid => {
                cr.set_line_cap(cairo::LineCap::Butt);
                cr.set_dash(&[], 0.0);
            }
            StrokeDash::Dashed => {
                cr.set_line_cap(cairo::LineCap::Butt);
                cr.set_dash(&[4.5, 3.0], 0.0);
            }
            StrokeDash::Dotted => {
                cr.set_line_cap(cairo::LineCap::Round);
                cr.set_dash(&[1.6, 2.4], 0.0);
            }
        }
        // Cairo draw callbacks cannot propagate Result.
        let _ = cr.stroke();
    }
    if stroke.stroke_holes {
        cr.new_path();
        trace_holes(cr, g);
        cr.set_dash(&[], 0.0);
        let hole_w = if stroke.stroke_outer {
            (stroke.width * 0.9).max(0.85)
        } else {
            stroke.width
        };
        cr.set_line_width(hole_w);
        // Cairo draw callbacks cannot propagate Result.
        let _ = cr.stroke();
    }
}

/// Draw a `TagShape` onto `cr` using `EvenOdd` holes and optional inset stroke.
pub fn paint_tag_shape(
    cr: &cairo::Context,
    geom: &TagShapeGeom,
    style: &TagShapeStyle,
    hover: HoverState,
) {
    if style.edit_mode != HalfEditMode::None && geom.kind == TagShapeKind::Tag {
        let full_w = geom.x1 + STROKE_INSET;
        let full_h = geom.y1 + STROKE_INSET;
        let (fill_x, fill_w, edit_x, edit_w) = match style.edit_mode {
            HalfEditMode::EditType => (
                geom.split_x,
                (full_w - geom.split_x).max(0.0),
                0.0,
                geom.split_x,
            ),
            HalfEditMode::EditLabel => (
                0.0,
                geom.split_x,
                geom.split_x,
                (full_w - geom.split_x).max(0.0),
            ),
            HalfEditMode::None => (0.0, full_w, 0.0, 0.0),
        };
        let fill_color = if style.fill.alpha() > 0.01 {
            style.fill
        } else {
            style
                .half_hover_tint
                .unwrap_or_else(|| rgba(0x80, 0x80, 0x80, 0.12))
        };
        // WidgetImpl::snapshot / Cairo draw callbacks cannot propagate Result.
        let _ = cr.save();
        cr.rectangle(fill_x, 0.0, fill_w, full_h);
        cr.clip();
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
        cr.new_path();
        trace_outer(cr, geom);
        trace_holes(cr, geom);
        set_rgba(cr, fill_color);
        let _ = cr.fill();
        if let Some(base_stroke) = &style.stroke {
            paint_stroke(cr, geom, base_stroke);
        }
        let _ = cr.restore();

        if let Some(es) = &style.edit_stroke {
            let _ = cr.save();
            cr.rectangle(edit_x, 0.0, edit_w, full_h);
            cr.clip();
            paint_stroke(cr, geom, es);
            let _ = cr.restore();
        }
        return;
    }

    let use_whole_hover = match style.hover_mode {
        HoverHighlight::Whole => hover != HoverState::None,
        HoverHighlight::SplitHalves => false,
    };
    let fill = if use_whole_hover {
        style.hover_fill
    } else {
        style.fill
    };
    cr.set_fill_rule(cairo::FillRule::EvenOdd);
    cr.new_path();
    trace_outer(cr, geom);
    trace_holes(cr, geom);
    set_rgba(cr, fill);
    // WidgetImpl::snapshot / Cairo draw callbacks cannot propagate Result.
    let _ = cr.fill();

    if style.hover_mode == HoverHighlight::SplitHalves {
        paint_half_hover(cr, geom, style, hover);
    }
    if let Some(stroke) = &style.stroke {
        paint_stroke(cr, geom, stroke);
    }
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> gdk::RGBA {
    gdk::RGBA::new(
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        a,
    )
}

fn solid(fill: gdk::RGBA, hover_fill: gdk::RGBA) -> TagShapeStyle {
    TagShapeStyle {
        fill,
        hover_fill,
        half_hover_tint: None,
        stroke: None,
        hover_mode: HoverHighlight::Whole,
        edit_mode: HalfEditMode::None,
        edit_stroke: None,
    }
}

fn stroked(
    fill: gdk::RGBA,
    hover_fill: gdk::RGBA,
    color: gdk::RGBA,
    width: f64,
    dash: StrokeDash,
) -> TagShapeStyle {
    let stroke_holes = fill.alpha() <= 0.25;
    TagShapeStyle {
        fill,
        hover_fill,
        half_hover_tint: None,
        stroke: Some(StrokeStyle {
            color,
            width,
            dash,
            stroke_outer: true,
            stroke_holes,
        }),
        hover_mode: HoverHighlight::Whole,
        edit_mode: HalfEditMode::None,
        edit_stroke: None,
    }
}

fn outlined(
    hover_fill: gdk::RGBA,
    color: gdk::RGBA,
    width: f64,
    dash: StrokeDash,
) -> TagShapeStyle {
    TagShapeStyle {
        fill: rgba(0, 0, 0, 0.0),
        hover_fill,
        half_hover_tint: None,
        stroke: Some(StrokeStyle {
            color,
            width,
            dash,
            stroke_outer: true,
            stroke_holes: true,
        }),
        hover_mode: HoverHighlight::Whole,
        edit_mode: HalfEditMode::None,
        edit_stroke: None,
    }
}

/// Theme-aware semantic style constructors matching `selector_typed_tag_shape`.
#[derive(Clone, Copy, Debug)]
pub struct TagShapePalette {
    pub is_dark: bool,
    pub chip_fill: gdk::RGBA,
    pub chip_hover: gdk::RGBA,
    pub half_tint: gdk::RGBA,
    pub neutral_fg: gdk::RGBA,
    pub calm_teal: gdk::RGBA,
    pub accent: gdk::RGBA,
    pub warning: gdk::RGBA,
    pub danger: gdk::RGBA,
    pub and_green: gdk::RGBA,
    pub not_rose: gdk::RGBA,
    pub nest_purple: gdk::RGBA,
    pub muted: gdk::RGBA,
}

impl TagShapePalette {
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            chip_fill: rgba(0x30, 0x33, 0x3a, 1.0),
            chip_hover: rgba(0x3b, 0x3f, 0x48, 1.0),
            half_tint: rgba(0xff, 0xff, 0xff, 0.12),
            neutral_fg: rgba(232, 234, 237, 1.0),
            calm_teal: rgba(96, 166, 174, 1.0),
            accent: rgba(0x35, 0x84, 0xe4, 1.0),
            warning: rgba(0xf5, 0xc2, 0x11, 1.0),
            danger: rgba(0xe0, 0x1b, 0x24, 1.0),
            and_green: rgba(104, 158, 132, 1.0),
            not_rose: rgba(176, 104, 108, 1.0),
            nest_purple: rgba(168, 120, 224, 1.0),
            muted: rgba(160, 165, 175, 1.0),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            chip_fill: rgba(0xe3, 0xe6, 0xea, 1.0),
            chip_hover: rgba(0xd5, 0xd9, 0xdf, 1.0),
            half_tint: rgba(0x00, 0x00, 0x00, 0.08),
            neutral_fg: rgba(31, 31, 31, 1.0),
            calm_teal: rgba(42, 114, 122, 1.0),
            accent: rgba(0x1c, 0x71, 0xd8, 1.0),
            warning: rgba(0xc7, 0x8b, 0x00, 1.0),
            danger: rgba(0xc0, 0x1c, 0x28, 1.0),
            and_green: rgba(58, 118, 92, 1.0),
            not_rose: rgba(154, 72, 78, 1.0),
            nest_purple: rgba(124, 72, 184, 1.0),
            muted: rgba(110, 115, 125, 1.0),
        }
    }

    pub fn for_theme(is_dark: bool) -> Self {
        if is_dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    fn tint(c: gdk::RGBA, a: f32) -> gdk::RGBA {
        gdk::RGBA::new(c.red(), c.green(), c.blue(), a)
    }

    pub fn default_chip(&self) -> TagShapeStyle {
        self.outline_default()
    }

    pub fn split_chip(&self) -> TagShapeStyle {
        let mut st = self.outline_default();
        st.half_hover_tint = Some(self.half_tint);
        st.hover_mode = HoverHighlight::SplitHalves;
        st
    }

    pub fn split_selected(&self) -> TagShapeStyle {
        let mut st = self.selected_blue_border();
        st.half_hover_tint = Some(self.half_tint);
        st.hover_mode = HoverHighlight::SplitHalves;
        st
    }

    pub fn selected_lv4(&self) -> TagShapeStyle {
        self.selected_blue_fill_border()
    }

    pub fn selected_neutral(&self) -> TagShapeStyle {
        let (base, hov) = if self.is_dark {
            (0.09, 0.15)
        } else {
            (0.07, 0.12)
        };
        stroked(
            Self::tint(self.neutral_fg, base),
            Self::tint(self.neutral_fg, hov),
            Self::tint(self.neutral_fg, 0.62),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn selected_calm_accent(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.calm_teal, 0.12),
            Self::tint(self.calm_teal, 0.18),
            Self::tint(self.calm_teal, 0.78),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn selected_soft_fill(&self) -> TagShapeStyle {
        let (base, hov) = if self.is_dark {
            (0.13, 0.19)
        } else {
            (0.10, 0.15)
        };
        stroked(
            Self::tint(self.neutral_fg, base),
            Self::tint(self.neutral_fg, hov),
            Self::tint(self.neutral_fg, 0.35),
            0.9,
            StrokeDash::Solid,
        )
    }

    pub fn selected_blue_border(&self) -> TagShapeStyle {
        outlined(
            Self::tint(self.accent, 0.08),
            Self::tint(self.accent, 0.90),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn selected_blue_fill_border(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.accent, 0.11),
            Self::tint(self.accent, 0.17),
            Self::tint(self.accent, 0.90),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn selected_blue_thick(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.accent, 0.11),
            Self::tint(self.accent, 0.17),
            Self::tint(self.accent, 0.92),
            1.8,
            StrokeDash::Solid,
        )
    }

    pub fn selected_blue_outer_only(&self, blue_bg: bool) -> TagShapeStyle {
        let (fill, hover) = if blue_bg {
            (Self::tint(self.accent, 0.11), Self::tint(self.accent, 0.17))
        } else {
            (self.chip_fill, self.chip_hover)
        };
        TagShapeStyle {
            fill,
            hover_fill: hover,
            half_hover_tint: None,
            stroke: Some(StrokeStyle {
                color: Self::tint(self.accent, 0.92),
                width: 1.0,
                dash: StrokeDash::Solid,
                stroke_outer: true,
                stroke_holes: false,
            }),
            hover_mode: HoverHighlight::Whole,
            edit_mode: HalfEditMode::None,
            edit_stroke: None,
        }
    }

    pub fn selected_blue_holes_only(&self, blue_bg: bool) -> TagShapeStyle {
        let (fill, hover) = if blue_bg {
            (Self::tint(self.accent, 0.11), Self::tint(self.accent, 0.17))
        } else {
            (self.chip_fill, self.chip_hover)
        };
        TagShapeStyle {
            fill,
            hover_fill: hover,
            half_hover_tint: None,
            stroke: Some(StrokeStyle {
                color: Self::tint(self.accent, 0.92),
                width: 1.0,
                dash: StrokeDash::Solid,
                stroke_outer: false,
                stroke_holes: true,
            }),
            hover_mode: HoverHighlight::Whole,
            edit_mode: HalfEditMode::None,
            edit_stroke: None,
        }
    }

    pub fn selected_blue_fill_only(&self) -> TagShapeStyle {
        solid(Self::tint(self.accent, 0.12), Self::tint(self.accent, 0.18))
    }

    pub fn selected(&self) -> TagShapeStyle {
        self.selected_blue_border()
    }

    pub fn half_edit_stroke(&self) -> StrokeStyle {
        StrokeStyle {
            color: Self::tint(self.neutral_fg, 0.72),
            width: 1.0,
            dash: StrokeDash::Solid,
            stroke_outer: true,
            stroke_holes: true,
        }
    }

    pub fn query_and(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.and_green, 0.12),
            Self::tint(self.and_green, 0.18),
            Self::tint(self.and_green, 0.80),
            1.0,
            StrokeDash::Dashed,
        )
    }

    pub fn query_not(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.not_rose, 0.11),
            Self::tint(self.not_rose, 0.17),
            Self::tint(self.not_rose, 0.82),
            1.0,
            StrokeDash::Dotted,
        )
    }

    pub fn query_nest(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.nest_purple, 0.11),
            Self::tint(self.nest_purple, 0.17),
            Self::tint(self.nest_purple, 0.82),
            1.0,
            StrokeDash::Dashed,
        )
    }

    pub fn exact(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.warning, 0.11),
            Self::tint(self.warning, 0.17),
            Self::tint(self.warning, 0.86),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn unremovable(&self) -> TagShapeStyle {
        let hover = if self.is_dark {
            rgba(0xff, 0xff, 0xff, 0.06)
        } else {
            rgba(0x00, 0x00, 0x00, 0.05)
        };
        outlined(
            hover,
            Self::tint(self.muted, if self.is_dark { 0.44 } else { 0.56 }),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn forbidden(&self) -> TagShapeStyle {
        let base = if self.is_dark { 0.45 } else { 0.55 };
        stroked(
            Self::tint(self.muted, 0.06),
            Self::tint(self.muted, 0.10),
            Self::tint(self.muted, base),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn indirect(&self) -> TagShapeStyle {
        outlined(
            Self::tint(self.muted, 0.08),
            Self::tint(self.muted, 0.45),
            1.0,
            StrokeDash::Dashed,
        )
    }

    pub fn error(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.danger, 0.12),
            Self::tint(self.danger, 0.18),
            self.danger,
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn adder(&self) -> TagShapeStyle {
        TagShapeStyle {
            fill: rgba(0, 0, 0, 0.0),
            hover_fill: Self::tint(self.muted, 0.10),
            half_hover_tint: Some(self.half_tint),
            stroke: Some(StrokeStyle {
                color: Self::tint(self.muted, 0.58),
                width: 1.0,
                dash: StrokeDash::Dashed,
                stroke_outer: true,
                stroke_holes: true,
            }),
            hover_mode: HoverHighlight::SplitHalves,
            edit_mode: HalfEditMode::None,
            edit_stroke: None,
        }
    }

    pub fn outline_default(&self) -> TagShapeStyle {
        let hover = if self.is_dark {
            rgba(0xff, 0xff, 0xff, 0.08)
        } else {
            rgba(0x00, 0x00, 0x00, 0.06)
        };
        outlined(
            hover,
            Self::tint(self.muted, if self.is_dark { 0.54 } else { 0.66 }),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn outline_selected(&self) -> TagShapeStyle {
        self.selected_blue_border()
    }

    pub fn outline_dashed(&self) -> TagShapeStyle {
        let hover = if self.is_dark {
            rgba(0xff, 0xff, 0xff, 0.08)
        } else {
            rgba(0x00, 0x00, 0x00, 0.06)
        };
        outlined(hover, Self::tint(self.muted, 0.60), 1.0, StrokeDash::Dashed)
    }

    pub fn outline_focus(&self) -> TagShapeStyle {
        let hover_a = if self.is_dark { 0.08 } else { 0.06 };
        outlined(
            Self::tint(self.neutral_fg, hover_a),
            Self::tint(self.neutral_fg, 0.26),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn stage_temp(&self) -> TagShapeStyle {
        let border_a = if self.is_dark { 0.60 } else { 0.78 };
        outlined(
            Self::tint(self.neutral_fg, 0.08),
            Self::tint(self.muted, border_a),
            1.0,
            StrokeDash::Dashed,
        )
    }

    pub fn stage_pinned(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.accent, 0.10),
            Self::tint(self.accent, 0.16),
            Self::tint(self.accent, 0.88),
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn stage_boost(&self) -> TagShapeStyle {
        stroked(
            Self::tint(self.accent, 0.16),
            Self::tint(self.accent, 0.22),
            self.accent,
            1.0,
            StrokeDash::Solid,
        )
    }

    pub fn focus_card(&self) -> TagShapeStyle {
        self.outline_focus()
    }

    pub fn focus_selected(&self) -> TagShapeStyle {
        self.outline_focus()
    }

    pub fn ghost(&self) -> TagShapeStyle {
        outlined(
            Self::tint(self.neutral_fg, 0.07),
            Self::tint(self.calm_teal, 0.72),
            1.0,
            StrokeDash::Dashed,
        )
    }

    pub fn decal_unchecked(&self) -> TagShapeStyle {
        let hover_a = if self.is_dark { 0.08 } else { 0.06 };
        outlined(
            Self::tint(self.neutral_fg, hover_a),
            Self::tint(self.neutral_fg, 0.34),
            1.0,
            StrokeDash::Dashed,
        )
    }

    pub fn decal_checked(&self) -> TagShapeStyle {
        self.selected_blue_fill_border()
    }

    pub fn decal_partial(&self) -> TagShapeStyle {
        outlined(
            Self::tint(self.accent, 0.08),
            Self::tint(self.accent, 0.82),
            1.0,
            StrokeDash::Dashed,
        )
    }
}

fn measure_opt(
    child: Option<&gtk::Widget>,
    orientation: gtk::Orientation,
    for_size: i32,
) -> (i32, i32) {
    let Some(w) = child.filter(|c| c.should_layout()) else {
        return (0, 0);
    };
    let eff_for = if orientation == gtk::Orientation::Vertical && for_size >= 0
    {
        let (h_min, _, _, _) = w.measure(gtk::Orientation::Horizontal, -1);
        for_size.max(h_min)
    } else {
        for_size
    };
    let (min, nat, _, _) = w.measure(orientation, eff_for);
    (min, nat)
}

fn replace_child(
    parent: &gtk::Widget,
    slot: &RefCell<Option<gtk::Widget>>,
    next: Option<gtk::Widget>,
) {
    if let Some(prev) = slot.borrow_mut().take() {
        prev.unparent();
    }
    if let Some(w) = next {
        w.set_parent(parent);
        slot.replace(Some(w));
    }
    parent.queue_resize();
}

fn center_offset(outer: i32, inner: i32) -> i32 {
    (f64::from((outer - inner).max(0)) * 0.5).round() as i32
}

const STACK_DX: f64 = 3.0;
const STACK_DY: f64 = 2.5;

fn scale_style_alpha(style: &TagShapeStyle, mul: f32) -> TagShapeStyle {
    let mut out = *style;
    out.fill.set_alpha(out.fill.alpha() * mul);
    out.hover_fill.set_alpha(out.hover_fill.alpha() * mul);
    if let Some(ref mut stroke) = out.stroke {
        stroke.color.set_alpha(stroke.color.alpha() * mul);
        stroke.stroke_holes = false;
    }
    out
}

mod imp {
    use super::*;

    pub struct TagShape {
        pub kind: Cell<TagShapeKind>,
        pub base_height: Cell<f64>,
        pub type_min_width: Cell<i32>,
        pub type_align: Cell<gtk::Align>,
        pub full_hit_children: Cell<bool>,
        pub stack_layers: Cell<u8>,
        pub split_x: Cell<f64>,
        pub split_xs: RefCell<Vec<f64>>,
        pub label_bands: RefCell<Vec<(f64, f64)>>,
        pub style: RefCell<TagShapeStyle>,
        pub hover: Cell<HoverState>,
        pub head_child: RefCell<Option<gtk::Widget>>,
        pub split_child: RefCell<Option<gtk::Widget>>,
        pub type_child: RefCell<Option<gtk::Widget>>,
        pub label_child: RefCell<Option<gtk::Widget>>,
        pub label_children: RefCell<Vec<gtk::Widget>>,
        pub single_child: RefCell<Option<gtk::Widget>>,
        pub chain_children: RefCell<Vec<gtk::Widget>>,
    }

    impl Default for TagShape {
        fn default() -> Self {
            Self {
                kind: Cell::new(TagShapeKind::Tag),
                base_height: Cell::new(28.0),
                type_min_width: Cell::new(0),
                type_align: Cell::new(gtk::Align::Center),
                full_hit_children: Cell::new(false),
                stack_layers: Cell::new(1),
                split_x: Cell::new(0.0),
                split_xs: RefCell::new(Vec::new()),
                label_bands: RefCell::new(Vec::new()),
                style: RefCell::new(TagShapeStyle::default()),
                hover: Cell::new(HoverState::None),
                head_child: RefCell::new(None),
                split_child: RefCell::new(None),
                type_child: RefCell::new(None),
                label_child: RefCell::new(None),
                label_children: RefCell::new(Vec::new()),
                single_child: RefCell::new(None),
                chain_children: RefCell::new(Vec::new()),
            }
        }
    }

    impl TagShape {
        fn stack_extra(&self) -> (i32, i32) {
            let layers = self.stack_layers.get();
            if layers <= 1 {
                return (0, 0);
            }
            let n = f64::from(layers - 1);
            ((n * STACK_DX).ceil() as i32, (n * STACK_DY).ceil() as i32)
        }
        pub fn set_hover(&self, next: HoverState) {
            if self.hover.replace(next) != next {
                self.obj().queue_draw();
            }
        }

        fn is_chain(&self) -> bool {
            matches!(
                self.kind.get(),
                TagShapeKind::ChainTag | TagShapeKind::ChainType
            )
        }

        pub fn hover_for_x(&self, x: f64) -> HoverState {
            let mode = self.style.borrow().hover_mode;
            if self.kind.get() != TagShapeKind::Tag
                || mode == HoverHighlight::Whole
            {
                return HoverState::Whole;
            }
            if x < self.split_x.get() {
                HoverState::Left
            } else {
                HoverState::Right
            }
        }

        fn metrics(&self) -> TagShapeMetrics {
            TagShapeMetrics::for_base_height(self.base_height.get())
        }

        fn has_visible_head(&self) -> bool {
            matches!(
                self.kind.get(),
                TagShapeKind::Tag
                    | TagShapeKind::Type
                    | TagShapeKind::MultiLabelTag
                    | TagShapeKind::ChainTag
                    | TagShapeKind::ChainType
            ) && self
                .head_child
                .borrow()
                .as_ref()
                .is_some_and(|c| c.should_layout())
        }

        fn head_layout(&self, m: &TagShapeMetrics) -> (i32, f64, i32, i32) {
            let base_left = (STROKE_INSET + m.pad_left_head).ceil() as i32;
            let cx = STROKE_INSET + m.slot_cx_offset;
            if !self.has_visible_head() {
                return (base_left, cx, 0, 0);
            }
            let head_ref = self.head_child.borrow();
            let (_, hw) = measure_opt(
                head_ref.as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let (_, hh) =
                measure_opt(head_ref.as_ref(), gtk::Orientation::Vertical, hw);
            let right_edge = cx + f64::from(hw) * 0.5 + 9.5 * m.scale;
            let eff_left = base_left.max(right_edge.ceil() as i32);
            (eff_left, cx, hw, hh)
        }

        fn allocate_head(&self, m: &TagShapeMetrics, h: i32) {
            if !self.has_visible_head() {
                return;
            }
            let (_, cx, hw, hh) = self.head_layout(m);
            let head_ref = self.head_child.borrow();
            if let Some(child) = head_ref.as_ref() {
                let hx = (cx - f64::from(hw) * 0.5)
                    .round()
                    .max(STROKE_INSET + 2.0) as i32;
                let hy = center_offset(h, hh);
                child.size_allocate(&gtk::Allocation::new(hx, hy, hw, hh), -1);
            }
        }

        fn has_visible_split(&self) -> bool {
            self.kind.get() == TagShapeKind::Tag
                && self
                    .split_child
                    .borrow()
                    .as_ref()
                    .is_some_and(|c| c.should_layout())
        }

        pub(super) fn split_layout(
            &self,
            m: &TagShapeMetrics,
        ) -> (i32, i32, i32) {
            let base_half = m.pad_split_half.ceil() as i32;
            if !self.has_visible_split() {
                return (base_half, 0, 0);
            }
            let split_ref = self.split_child.borrow();
            let (_, sw) = measure_opt(
                split_ref.as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let (_, sh) =
                measure_opt(split_ref.as_ref(), gtk::Orientation::Vertical, sw);
            let needed = (f64::from(sw) * 0.5 + 9.5 * m.scale).ceil() as i32;
            (base_half.max(needed), sw, sh)
        }

        fn allocate_split(&self, m: &TagShapeMetrics, h: i32) {
            if !self.has_visible_split() {
                return;
            }
            let (_, sw, sh) = self.split_layout(m);
            let split_ref = self.split_child.borrow();
            if let Some(child) = split_ref.as_ref() {
                let sx =
                    (self.split_x.get() - f64::from(sw) * 0.5).round() as i32;
                let sy = center_offset(h, sh);
                child.size_allocate(&gtk::Allocation::new(sx, sy, sw, sh), -1);
            }
        }

        fn tag_h_pads(&self, m: &TagShapeMetrics) -> (i32, i32, i32) {
            if self.full_hit_children.get() {
                return (0, 0, 0);
            }
            let left = self.head_layout(m).0;
            let (split_half, _, _) = self.split_layout(m);
            let right = (STROKE_INSET + m.pad_right_cap).ceil() as i32;
            (left, split_half * 2, right)
        }

        fn single_h_pads(&self, m: &TagShapeMetrics) -> (i32, i32) {
            let (left, right_m) = match self.kind.get() {
                TagShapeKind::Type | TagShapeKind::ChainType => {
                    (self.head_layout(m).0, m.pad_right_perf)
                }
                TagShapeKind::Label => (
                    (STROKE_INSET + m.pad_left_perf).ceil() as i32,
                    m.pad_right_cap,
                ),
                TagShapeKind::Tag
                | TagShapeKind::MultiLabelTag
                | TagShapeKind::ChainTag => {
                    (self.head_layout(m).0, m.pad_right_cap)
                }
            };
            (left, (STROKE_INSET + right_m).ceil() as i32)
        }

        fn chain_right_pad(&self, m: &TagShapeMetrics) -> i32 {
            let right_m = if self.kind.get() == TagShapeKind::ChainType {
                m.pad_right_perf
            } else {
                m.pad_right_cap
            };
            (STROKE_INSET + right_m).ceil() as i32
        }

        fn measure_chain_h(&self, m: &TagShapeMetrics) -> (i32, i32) {
            let left = self.head_layout(m).0;
            let split_gap = (m.pad_split_half.ceil() as i32) * 2;
            let right = self.chain_right_pad(m);
            let children = self.chain_children.borrow();
            let mut min_sum = 0;
            let mut nat_sum = 0;
            let mut count = 0;
            for c in children.iter().filter(|c| c.should_layout()) {
                let (cm, cn, _, _) =
                    c.measure(gtk::Orientation::Horizontal, -1);
                min_sum += cm;
                nat_sum += cn;
                count += 1;
            }
            let gaps = if count > 1 {
                (count - 1) * split_gap
            } else {
                0
            };
            (left + min_sum + gaps + right, left + nat_sum + gaps + right)
        }

        fn measure_chain_v(&self, m: &TagShapeMetrics) -> (i32, i32) {
            let children = self.chain_children.borrow();
            let mut inner_min = 0;
            let mut inner_nat = 0;
            for c in children.iter().filter(|c| c.should_layout()) {
                let (cm, cn) =
                    measure_opt(Some(c), gtk::Orientation::Vertical, -1);
                inner_min = inner_min.max(cm);
                inner_nat = inner_nat.max(cn);
            }
            let (_, _, _, head_h) = self.head_layout(m);
            let v_pad = (m.pad_v + STROKE_INSET).ceil() as i32;
            let base_total =
                (self.base_height.get() + STROKE_INSET * 2.0).ceil() as i32;
            let min_h = (inner_min.max(head_h) + v_pad * 2).max(base_total);
            let nat_h = (inner_nat.max(head_h) + v_pad * 2).max(base_total);
            (min_h, nat_h)
        }

        fn allocate_chain(&self, m: &TagShapeMetrics, h: i32) {
            self.allocate_head(m, h);
            let left = self.head_layout(m).0;
            let split_half = m.pad_split_half.ceil() as i32;
            let children = self.chain_children.borrow();
            let mut cursor = left;
            let mut splits = Vec::new();
            let mut seen = 0;
            for child in children.iter().filter(|c| c.should_layout()) {
                if seen > 0 {
                    splits.push(f64::from(cursor + split_half));
                    cursor += split_half * 2;
                }
                let (_, cw, _, _) =
                    child.measure(gtk::Orientation::Horizontal, -1);
                let (_, ch) =
                    measure_opt(Some(child), gtk::Orientation::Vertical, cw);
                let cy = center_offset(h, ch);
                child.size_allocate(
                    &gtk::Allocation::new(cursor, cy, cw, ch),
                    -1,
                );
                cursor += cw;
                seen += 1;
            }
            self.split_xs.replace(splits);
        }

        fn measure_tag_h(&self, m: &TagShapeMetrics) -> (i32, i32) {
            let (left, split_gap, right) = self.tag_h_pads(m);
            let tmin_req = self.type_min_width.get().max(0);
            let (t_min, t_nat) = measure_opt(
                self.type_child.borrow().as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let (l_min, l_nat) = measure_opt(
                self.label_child.borrow().as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let min = left + t_min.max(tmin_req) + split_gap + l_min + right;
            let nat = left + t_nat.max(tmin_req) + split_gap + l_nat + right;
            (min, nat)
        }

        fn measure_tag_v(
            &self,
            m: &TagShapeMetrics,
            for_size: i32,
        ) -> (i32, i32) {
            let (left, split_gap, right) = self.tag_h_pads(m);
            let tmin_req = self.type_min_width.get().max(0);
            let (_, t_nat) = measure_opt(
                self.type_child.borrow().as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let type_w = t_nat.max(tmin_req);
            let (t_min_h, t_nat_h) = measure_opt(
                self.type_child.borrow().as_ref(),
                gtk::Orientation::Vertical,
                type_w.max(-1),
            );
            let l_for = if for_size > 0 {
                (for_size - left - type_w - split_gap - right).max(1)
            } else {
                -1
            };
            let (l_min_h, l_nat_h) = measure_opt(
                self.label_child.borrow().as_ref(),
                gtk::Orientation::Vertical,
                l_for,
            );
            let v_pad = if self.full_hit_children.get() {
                0
            } else {
                (m.pad_v + STROKE_INSET).ceil() as i32
            };
            let base_total =
                (self.base_height.get() + STROKE_INSET * 2.0).ceil() as i32;
            let (_, _, _, head_h) = self.head_layout(m);
            let (_, _, split_h) = self.split_layout(m);
            let inner_min = t_min_h.max(l_min_h).max(head_h).max(split_h);
            let inner_nat = t_nat_h.max(l_nat_h).max(head_h).max(split_h);
            let min_h = (inner_min + v_pad * 2).max(base_total);
            let nat_h = (inner_nat + v_pad * 2).max(base_total);
            (min_h, nat_h)
        }

        fn allocate_tag(&self, m: &TagShapeMetrics, w: i32, h: i32) {
            let tmin_req = self.type_min_width.get().max(0);
            let type_ref = self.type_child.borrow();
            let label_ref = self.label_child.borrow();
            let (_, t_nat) = measure_opt(
                type_ref.as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            if self.full_hit_children.get() {
                let min_sx =
                    (STROKE_INSET + m.chamfer_dx + m.notch_r).ceil() as i32;
                let max_sx = ((w as f64 - STROKE_INSET - m.right_r - m.notch_r)
                    .floor() as i32)
                    .max(min_sx);
                let sx_i = t_nat.max(tmin_req).clamp(min_sx, max_sx);
                self.split_x.set(f64::from(sx_i));
                if let Some(tw) = type_ref.as_ref() {
                    if tw.should_layout() {
                        tw.size_allocate(
                            &gtk::Allocation::new(0, 0, sx_i, h),
                            -1,
                        );
                    }
                }
                if let Some(lw) = label_ref.as_ref() {
                    if lw.should_layout() {
                        let rw = (w - sx_i).max(0);
                        lw.size_allocate(
                            &gtk::Allocation::new(sx_i, 0, rw, h),
                            -1,
                        );
                    }
                }
                self.allocate_split(m, h);
                return;
            }
            let left = self.head_layout(m).0;
            let (split_half, _, _) = self.split_layout(m);
            let right = (STROKE_INSET + m.pad_right_cap).ceil() as i32;
            let type_slot_w = t_nat.max(tmin_req);
            let sx = f64::from(left + type_slot_w + split_half);
            self.split_x.set(sx);
            self.allocate_head(m, h);
            self.allocate_split(m, h);
            let v_pad = (m.pad_v + STROKE_INSET).ceil() as i32;
            let inner_h = (h - v_pad * 2).max(0);
            if let Some(tw) = type_ref.as_ref().filter(|c| c.should_layout()) {
                let (_, th) = measure_opt(
                    Some(tw),
                    gtk::Orientation::Vertical,
                    type_slot_w,
                );
                let th = th.min(inner_h.max(th));
                let alloc_w = if tmin_req > 0
                    && self.type_align.get() == gtk::Align::Start
                {
                    type_slot_w
                } else {
                    t_nat.min(type_slot_w)
                };
                let slack = (type_slot_w - alloc_w).max(0);
                let tx = match self.type_align.get() {
                    gtk::Align::Start => left,
                    gtk::Align::End => left + slack,
                    _ => left + (f64::from(slack) * 0.5).round() as i32,
                };
                let ty = center_offset(h, th);
                tw.size_allocate(
                    &gtk::Allocation::new(tx, ty, alloc_w, th),
                    -1,
                );
            }
            if let Some(lw) = label_ref.as_ref().filter(|c| c.should_layout()) {
                let lx = left + type_slot_w + split_half * 2;
                let lw_avail = (w - lx - right).max(0);
                let (_, lh) =
                    measure_opt(Some(lw), gtk::Orientation::Vertical, lw_avail);
                let ly = center_offset(h, lh);
                lw.size_allocate(
                    &gtk::Allocation::new(lx, ly, lw_avail, lh),
                    -1,
                );
            }
        }

        fn measure_multi_label_h(&self, m: &TagShapeMetrics) -> (i32, i32) {
            let (left, split_gap, right) = self.tag_h_pads(m);
            let tmin_req = self.type_min_width.get().max(0);
            let (t_min, t_nat) = measure_opt(
                self.type_child.borrow().as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let mut l_min = 0;
            let mut l_nat = 0;
            for c in self
                .label_children
                .borrow()
                .iter()
                .filter(|c| c.should_layout())
            {
                let (cm, cn) =
                    measure_opt(Some(c), gtk::Orientation::Horizontal, -1);
                l_min = l_min.max(cm);
                l_nat = l_nat.max(cn);
            }
            let min = left + t_min.max(tmin_req) + split_gap + l_min + right;
            let nat = left + t_nat.max(tmin_req) + split_gap + l_nat + right;
            (min, nat)
        }

        fn measure_multi_label_v(
            &self,
            m: &TagShapeMetrics,
            for_size: i32,
        ) -> (i32, i32) {
            let (left, split_gap, right) = self.tag_h_pads(m);
            let tmin_req = self.type_min_width.get().max(0);
            let (_, t_nat) = measure_opt(
                self.type_child.borrow().as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let type_w = t_nat.max(tmin_req);
            let (t_min_h, t_nat_h) = measure_opt(
                self.type_child.borrow().as_ref(),
                gtk::Orientation::Vertical,
                type_w.max(-1),
            );
            let l_for = if for_size > 0 {
                (for_size - left - type_w - split_gap - right).max(1)
            } else {
                -1
            };
            let v_pad_in = m.pad_v.ceil() as i32;
            let base_band = self.base_height.get().round() as i32;
            let gap_i = multi_label_gap(m).round() as i32;
            let mut sum_min = 0;
            let mut sum_nat = 0;
            let mut count = 0;
            for c in self
                .label_children
                .borrow()
                .iter()
                .filter(|c| c.should_layout())
            {
                let (cm, cn) =
                    measure_opt(Some(c), gtk::Orientation::Vertical, l_for);
                sum_min += (cm + v_pad_in * 2).max(base_band);
                sum_nat += (cn + v_pad_in * 2).max(base_band);
                count += 1;
            }
            let total_gaps = if count > 1 { (count - 1) * gap_i } else { 0 };
            let inset_2 = (STROKE_INSET * 2.0).ceil() as i32;
            let v_pad = (m.pad_v + STROKE_INSET).ceil() as i32;
            let (_, _, _, head_h) = self.head_layout(m);
            let min_type_h = t_min_h.max(head_h) + v_pad * 2;
            let nat_type_h = t_nat_h.max(head_h) + v_pad * 2;
            let min_h = (sum_min + total_gaps + inset_2).max(min_type_h);
            let nat_h = (sum_nat + total_gaps + inset_2).max(nat_type_h);
            (min_h, nat_h)
        }

        fn allocate_multi_label(&self, m: &TagShapeMetrics, w: i32, h: i32) {
            let tmin_req = self.type_min_width.get().max(0);
            let type_ref = self.type_child.borrow();
            let (_, t_nat) = measure_opt(
                type_ref.as_ref(),
                gtk::Orientation::Horizontal,
                -1,
            );
            let left = self.head_layout(m).0;
            let (split_half, _, _) = self.split_layout(m);
            let right = (STROKE_INSET + m.pad_right_cap).ceil() as i32;
            let type_slot_w = t_nat.max(tmin_req);
            let sx = f64::from(left + type_slot_w + split_half);
            self.split_x.set(sx);
            self.allocate_head(m, h);
            let v_pad = (m.pad_v + STROKE_INSET).ceil() as i32;
            let inner_h = (h - v_pad * 2).max(0);
            if let Some(tw) = type_ref.as_ref().filter(|c| c.should_layout()) {
                let (_, th) = measure_opt(
                    Some(tw),
                    gtk::Orientation::Vertical,
                    type_slot_w,
                );
                let th = th.min(inner_h.max(th));
                let alloc_w = if tmin_req > 0
                    && self.type_align.get() == gtk::Align::Start
                {
                    type_slot_w
                } else {
                    t_nat.min(type_slot_w)
                };
                let slack = (type_slot_w - alloc_w).max(0);
                let tx = match self.type_align.get() {
                    gtk::Align::Start => left,
                    gtk::Align::End => left + slack,
                    _ => left + (f64::from(slack) * 0.5).round() as i32,
                };
                let ty = center_offset(h, th);
                tw.size_allocate(
                    &gtk::Allocation::new(tx, ty, alloc_w, th),
                    -1,
                );
            }
            let lx = left + type_slot_w + split_half * 2;
            let lw_avail = (w - lx - right).max(0);
            let v_pad_in = m.pad_v.ceil() as i32;
            let base_band = self.base_height.get();
            let gap = multi_label_gap(m);
            let labels = self.label_children.borrow();
            let visible: Vec<&gtk::Widget> =
                labels.iter().filter(|c| c.should_layout()).collect();
            let mut desired_h: Vec<f64> = Vec::with_capacity(visible.len());
            for child in &visible {
                let (_, ch) = measure_opt(
                    Some(*child),
                    gtk::Orientation::Vertical,
                    lw_avail,
                );
                desired_h.push(f64::from(ch + v_pad_in * 2).max(base_band));
            }
            let total_gaps = if visible.len() > 1 {
                f64::from((visible.len() - 1) as i32) * gap
            } else {
                0.0
            };
            let sum_desired: f64 = desired_h.iter().sum();
            let y_top = STROKE_INSET;
            let y_bot = (f64::from(h) - STROKE_INSET).max(y_top + 1.0);
            let avail_bands = (y_bot - y_top - total_gaps).max(1.0);
            let extra = (avail_bands - sum_desired).max(0.0);
            let per_extra = if visible.is_empty() {
                0.0
            } else {
                extra / visible.len() as f64
            };
            let mut y = y_top;
            let mut bands = Vec::with_capacity(visible.len());
            for (idx, child) in visible.iter().enumerate() {
                let bh = desired_h[idx] + per_extra;
                let by0 = y;
                let by1 = if idx + 1 == visible.len() {
                    y_bot
                } else {
                    (y + bh).min(y_bot)
                };
                let alloc_y = by0.round() as i32;
                let alloc_h = (by1 - by0).round().max(1.0) as i32;
                child.size_allocate(
                    &gtk::Allocation::new(lx, alloc_y, lw_avail, alloc_h),
                    -1,
                );
                bands.push((by0, by1));
                y = by1 + gap;
            }
            self.label_bands.replace(bands);
        }

        fn allocate_single(&self, m: &TagShapeMetrics, w: i32, h: i32) {
            self.allocate_head(m, h);
            let single_ref = self.single_child.borrow();
            let Some(child) = single_ref.as_ref().filter(|c| c.should_layout())
            else {
                return;
            };
            if self.full_hit_children.get() {
                child.size_allocate(&gtk::Allocation::new(0, 0, w, h), -1);
                return;
            }
            let (left, right) = self.single_h_pads(m);
            let avail_w = (w - left - right).max(0);
            let (_, ch) =
                measure_opt(Some(child), gtk::Orientation::Vertical, avail_w);
            let cy = center_offset(h, ch);
            child.size_allocate(
                &gtk::Allocation::new(left, cy, avail_w, ch),
                -1,
            );
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TagShape {
        const NAME: &'static str = "SelectorTagShape";
        type Type = super::TagShape;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for TagShape {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.add_css_class("tag-shape");
            let motion = gtk::EventControllerMotion::new();
            motion.set_propagation_phase(gtk::PropagationPhase::Capture);
            let weak_e = obj.downgrade();
            motion.connect_enter(move |_, x, _| {
                if let Some(w) = weak_e.upgrade() {
                    w.imp().set_hover(w.imp().hover_for_x(x));
                }
            });
            let weak_m = obj.downgrade();
            motion.connect_motion(move |_, x, _| {
                if let Some(w) = weak_m.upgrade() {
                    w.imp().set_hover(w.imp().hover_for_x(x));
                }
            });
            let weak_l = obj.downgrade();
            motion.connect_leave(move |_| {
                if let Some(w) = weak_l.upgrade() {
                    w.imp().set_hover(HoverState::None);
                }
            });
            obj.add_controller(motion);
        }

        fn dispose(&self) {
            replace_child(self.obj().upcast_ref(), &self.head_child, None);
            replace_child(self.obj().upcast_ref(), &self.split_child, None);
            replace_child(self.obj().upcast_ref(), &self.type_child, None);
            replace_child(self.obj().upcast_ref(), &self.label_child, None);
            for prev in self.label_children.borrow_mut().drain(..) {
                prev.unparent();
            }
            replace_child(self.obj().upcast_ref(), &self.single_child, None);
            for prev in self.chain_children.borrow_mut().drain(..) {
                prev.unparent();
            }
        }
    }

    impl WidgetImpl for TagShape {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let m = self.metrics();
            let (min, nat) = match (self.kind.get(), orientation) {
                (TagShapeKind::Tag, gtk::Orientation::Horizontal) => {
                    self.measure_tag_h(&m)
                }
                (TagShapeKind::Tag, gtk::Orientation::Vertical) => {
                    self.measure_tag_v(&m, for_size)
                }
                (TagShapeKind::MultiLabelTag, gtk::Orientation::Horizontal) => {
                    self.measure_multi_label_h(&m)
                }
                (TagShapeKind::MultiLabelTag, gtk::Orientation::Vertical) => {
                    self.measure_multi_label_v(&m, for_size)
                }
                (
                    TagShapeKind::ChainTag | TagShapeKind::ChainType,
                    gtk::Orientation::Horizontal,
                ) => self.measure_chain_h(&m),
                (
                    TagShapeKind::ChainTag | TagShapeKind::ChainType,
                    gtk::Orientation::Vertical,
                ) => self.measure_chain_v(&m),
                (_, gtk::Orientation::Horizontal) => {
                    let (left, right) = if self.full_hit_children.get() {
                        (0, 0)
                    } else {
                        self.single_h_pads(&m)
                    };
                    let tmin = if self.kind.get() == TagShapeKind::Type {
                        self.type_min_width.get().max(0)
                    } else {
                        0
                    };
                    let (cmin, cnat) = measure_opt(
                        self.single_child.borrow().as_ref(),
                        gtk::Orientation::Horizontal,
                        -1,
                    );
                    (
                        left + cmin.max(tmin) + right,
                        left + cnat.max(tmin) + right,
                    )
                }
                (_, gtk::Orientation::Vertical) => {
                    let (left, right) = if self.full_hit_children.get() {
                        (0, 0)
                    } else {
                        self.single_h_pads(&m)
                    };
                    let c_for = if for_size > 0 {
                        (for_size - left - right).max(1)
                    } else {
                        -1
                    };
                    let (cmin, cnat) = measure_opt(
                        self.single_child.borrow().as_ref(),
                        gtk::Orientation::Vertical,
                        c_for,
                    );
                    let v_pad = if self.full_hit_children.get() {
                        0
                    } else {
                        (m.pad_v + STROKE_INSET).ceil() as i32
                    };
                    let (_, _, _, head_h) = self.head_layout(&m);
                    let base_total = (self.base_height.get()
                        + STROKE_INSET * 2.0)
                        .ceil() as i32;
                    (
                        (cmin.max(head_h) + v_pad * 2).max(base_total),
                        (cnat.max(head_h) + v_pad * 2).max(base_total),
                    )
                }
                _ => (0, 0),
            };
            let (extra_w, extra_h) = self.stack_extra();
            let extra = match orientation {
                gtk::Orientation::Horizontal => extra_w,
                gtk::Orientation::Vertical => extra_h,
                _ => 0,
            };
            (min + extra, nat + extra, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let m = self.metrics();
            let (extra_w, extra_h) = self.stack_extra();
            let fw = (width - extra_w).max(1);
            let fh = (height - extra_h).max(1);
            if self.kind.get() == TagShapeKind::Tag {
                self.allocate_tag(&m, fw, fh);
            } else if self.kind.get() == TagShapeKind::MultiLabelTag {
                self.allocate_multi_label(&m, fw, fh);
            } else if self.is_chain() {
                self.allocate_chain(&m, fh);
            } else {
                self.allocate_single(&m, fw, fh);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let w = f64::from(obj.width());
            let h = f64::from(obj.height());
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let (extra_w, extra_h) = self.stack_extra();
            let fw = (w - f64::from(extra_w)).max(1.0);
            let fh = (h - f64::from(extra_h)).max(1.0);
            let rect = graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
            let cr = snapshot.append_cairo(&rect);
            let geom = if self.kind.get() == TagShapeKind::MultiLabelTag {
                TagShapeGeom::compute_multi_label(
                    fw,
                    fh,
                    self.base_height.get(),
                    self.split_x.get(),
                    &self.label_bands.borrow(),
                    self.has_visible_head(),
                )
            } else if self.is_chain() {
                TagShapeGeom::compute_chain(
                    self.kind.get(),
                    fw,
                    fh,
                    self.base_height.get(),
                    &self.split_xs.borrow(),
                    self.has_visible_head(),
                )
            } else {
                TagShapeGeom::compute(
                    self.kind.get(),
                    fw,
                    fh,
                    self.base_height.get(),
                    self.split_x.get(),
                    self.has_visible_head(),
                    self.has_visible_split(),
                )
            };
            let style = *self.style.borrow();
            let layers = self.stack_layers.get();
            if layers > 1 {
                for i in (1..layers).rev() {
                    let ox = f64::from(i) * STACK_DX;
                    let oy = f64::from(i) * STACK_DY;
                    let prev_ox = f64::from(i - 1) * STACK_DX;
                    let prev_oy = f64::from(i - 1) * STACK_DY;
                    let mul = if i == 1 { 0.68 } else { 0.42 };
                    let back_style = scale_style_alpha(&style, mul);
                    // Cairo draw callbacks cannot propagate Result.
                    let _ = cr.save();
                    cr.set_fill_rule(cairo::FillRule::EvenOdd);
                    cr.new_path();
                    cr.rectangle(0.0, 0.0, w, h);
                    cr.translate(prev_ox, prev_oy);
                    trace_outer(&cr, &geom);
                    cr.translate(-prev_ox, -prev_oy);
                    cr.clip();
                    cr.translate(ox, oy);
                    paint_tag_shape(&cr, &geom, &back_style, HoverState::None);
                    let _ = cr.restore();
                }
            }
            paint_tag_shape(&cr, &geom, &style, self.hover.get());
            self.parent_snapshot(snapshot);
        }
    }
}

glib::wrapper! {
    /// Ticket/perforation container for `Tag`, `Type`, and `Label`.
    pub struct TagShape(ObjectSubclass<imp::TagShape>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TagShape {
    pub fn new(kind: TagShapeKind, base_height: f64) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().kind.set(kind);
        obj.imp().base_height.set(base_height.max(MIN_BASE_HEIGHT));
        obj.set_halign(gtk::Align::Start);
        obj.set_valign(gtk::Align::Center);
        obj
    }

    pub fn set_kind(&self, kind: TagShapeKind) {
        if self.imp().kind.replace(kind) != kind {
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn kind(&self) -> TagShapeKind {
        self.imp().kind.get()
    }

    pub fn set_base_height(&self, height: f64) {
        let clamped = height.max(MIN_BASE_HEIGHT);
        if (self.imp().base_height.get() - clamped).abs() > f64::EPSILON {
            self.imp().base_height.set(clamped);
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn base_height(&self) -> f64 {
        self.imp().base_height.get()
    }

    pub fn set_style(&self, style: TagShapeStyle) {
        self.imp().style.replace(style);
        self.queue_draw();
    }

    pub fn set_type_min_width(&self, width: i32) {
        let clamped = width.max(0);
        if self.imp().type_min_width.replace(clamped) != clamped {
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn set_type_align(&self, align: gtk::Align) {
        if self.imp().type_align.replace(align) != align {
            self.queue_allocate();
        }
    }

    pub fn set_full_hit_children(&self, full_hit: bool) {
        if self.imp().full_hit_children.replace(full_hit) != full_hit {
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn set_stack_layers(&self, layers: u8) {
        let clamped = layers.max(1);
        if self.imp().stack_layers.replace(clamped) != clamped {
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn set_head_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let next = child.map(|w| w.clone().upcast());
        replace_child(self.upcast_ref(), &self.imp().head_child, next);
        self.queue_draw();
    }

    pub fn set_split_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let next = child.map(|w| w.clone().upcast());
        replace_child(self.upcast_ref(), &self.imp().split_child, next);
        self.queue_draw();
    }

    pub fn set_type_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let next = child.map(|w| w.clone().upcast());
        replace_child(self.upcast_ref(), &self.imp().type_child, next);
    }

    pub fn set_label_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let next = child.map(|w| w.clone().upcast());
        replace_child(self.upcast_ref(), &self.imp().label_child, next);
    }

    pub fn set_label_children(&self, children: Vec<gtk::Widget>) {
        let mut slot = self.imp().label_children.borrow_mut();
        for prev in slot.drain(..) {
            prev.unparent();
        }
        let parent: &gtk::Widget = self.upcast_ref();
        for child in children {
            child.set_parent(parent);
            slot.push(child);
        }
        self.queue_resize();
        self.queue_draw();
    }

    pub fn set_single_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let next = child.map(|w| w.clone().upcast());
        replace_child(self.upcast_ref(), &self.imp().single_child, next);
    }

    pub fn set_chain_children(&self, children: Vec<gtk::Widget>) {
        let mut slot = self.imp().chain_children.borrow_mut();
        for prev in slot.drain(..) {
            prev.unparent();
        }
        let parent: &gtk::Widget = self.upcast_ref();
        for child in children {
            child.set_parent(parent);
            slot.push(child);
        }
        self.queue_resize();
        self.queue_draw();
    }

    pub fn split_x(&self) -> f64 {
        self.imp().split_x.get()
    }

    /// Return `(left, split_half, right, vertical)` padding in pixels.
    pub fn padding_insets(&self) -> (i32, i32, i32, i32) {
        let m = TagShapeMetrics::for_base_height(self.imp().base_height.get());
        let left_m = match self.imp().kind.get() {
            TagShapeKind::Label => m.pad_left_perf,
            TagShapeKind::Tag
            | TagShapeKind::Type
            | TagShapeKind::MultiLabelTag
            | TagShapeKind::ChainTag
            | TagShapeKind::ChainType => m.pad_left_head,
        };
        let right_m = match self.imp().kind.get() {
            TagShapeKind::Type | TagShapeKind::ChainType => m.pad_right_perf,
            TagShapeKind::Tag
            | TagShapeKind::MultiLabelTag
            | TagShapeKind::ChainTag
            | TagShapeKind::Label => m.pad_right_cap,
        };
        let split_half = self.imp().split_layout(&m).0;
        (
            (STROKE_INSET + left_m).ceil() as i32,
            split_half,
            (STROKE_INSET + right_m).ceil() as i32,
            (STROKE_INSET + m.pad_v).ceil() as i32,
        )
    }

    /// Build a `(type_widget, label_widget)` chip using default label styles.
    pub fn tag_text(
        base_height: f64,
        type_text: &str,
        label_text: &str,
        style: TagShapeStyle,
    ) -> Self {
        let chip = Self::new(TagShapeKind::Tag, base_height);
        chip.set_style(style);
        let ty = gtk::Label::new(Some(type_text));
        ty.add_css_class("tag-shape-type");
        let lbl = gtk::Label::new(Some(label_text));
        lbl.add_css_class("tag-shape-label");
        chip.set_type_child(Some(&ty));
        chip.set_label_child(Some(&lbl));
        chip
    }

    /// Build a standalone `Type` chip without trailing colon.
    pub fn type_text(
        base_height: f64,
        type_text: &str,
        style: TagShapeStyle,
    ) -> Self {
        let chip = Self::new(TagShapeKind::Type, base_height);
        chip.set_style(style);
        let ty = gtk::Label::new(Some(type_text));
        ty.add_css_class("tag-shape-type");
        chip.set_single_child(Some(&ty));
        chip
    }

    /// Build a unified TTFM nest (`&:`) chain ending with a rounded Label cap.
    pub fn chain_tag_text(
        base_height: f64,
        types: &[&str],
        label_text: &str,
        style: TagShapeStyle,
    ) -> Self {
        let chip = Self::new(TagShapeKind::ChainTag, base_height);
        chip.set_style(style);
        let mut children: Vec<gtk::Widget> =
            Vec::with_capacity(types.len() + 1);
        for ty_text in types {
            let ty = gtk::Label::new(Some(ty_text));
            ty.add_css_class("tag-shape-type");
            children.push(ty.upcast());
        }
        let lbl = gtk::Label::new(Some(label_text));
        lbl.add_css_class("tag-shape-label");
        children.push(lbl.upcast());
        chip.set_chain_children(children);
        chip
    }

    /// Build a unified TTFM nest (`&:`) chain ending with a half-perforation.
    pub fn chain_type_text(
        base_height: f64,
        types: &[&str],
        style: TagShapeStyle,
    ) -> Self {
        let chip = Self::new(TagShapeKind::ChainType, base_height);
        chip.set_style(style);
        let mut children: Vec<gtk::Widget> = Vec::with_capacity(types.len());
        for ty_text in types {
            let ty = gtk::Label::new(Some(ty_text));
            ty.add_css_class("tag-shape-type");
            children.push(ty.upcast());
        }
        chip.set_chain_children(children);
        chip
    }

    /// Build a standalone `Label` chip matching the right half of `Tag`.
    pub fn label_text(
        base_height: f64,
        label_text: &str,
        style: TagShapeStyle,
    ) -> Self {
        let chip = Self::new(TagShapeKind::Label, base_height);
        chip.set_style(style);
        let lbl = gtk::Label::new(Some(label_text));
        lbl.add_css_class("tag-shape-label");
        chip.set_single_child(Some(&lbl));
        chip
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BracketStyle {
    Tinted,
    #[default]
    DottedCorners,
    CornersOnly,
}

fn trace_rounded_rect(
    cr: &cairo::Context,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    r: f64,
) {
    let rad = r.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
    cr.new_path();
    cr.arc(x1 - rad, y0 + rad, rad, 1.5 * PI, 2.0 * PI);
    cr.arc(x1 - rad, y1 - rad, rad, 0.0, FRAC_PI_2);
    cr.arc(x0 + rad, y1 - rad, rad, FRAC_PI_2, PI);
    cr.arc(x0 + rad, y0 + rad, rad, PI, 1.5 * PI);
    cr.close_path();
}

fn edge_width(base: f64, merge: u8) -> f64 {
    (base + 0.7 * f64::from(merge.saturating_sub(1))).min(2.85)
}

fn dot_style(level: u8) -> (f64, f32) {
    match level {
        0 | 1 => (0.60, 0.44),
        2 => (0.90, 0.50),
        3 => (1.20, 0.56),
        4 => (1.20, 0.78),
        _ => (1.20, 1.00),
    }
}

fn paint_dot_run_h(
    cr: &cairo::Context,
    grid_origin_x: f64,
    span: f64,
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    color: gdk::RGBA,
    depth: u8,
) {
    let min_x = x0 + span + 1.5;
    let max_x = x1 - span - 1.5;
    if max_x < min_x {
        return;
    }
    let (r, am) = dot_style(depth);
    let first_local = grid_origin_x + 1.5 + span + 2.5;
    let k0 = ((min_x - first_local) / 6.0).ceil();
    let dot_color = gdk::RGBA::new(
        color.red(),
        color.green(),
        color.blue(),
        color.alpha() * am,
    );
    set_rgba(cr, dot_color);
    cr.new_path();
    let mut x = first_local + k0 * 6.0;
    while x <= max_x + 0.01 {
        cr.new_sub_path();
        cr.arc(x, y0, r, 0.0, 2.0 * PI);
        cr.new_sub_path();
        cr.arc(x, y1, r, 0.0, 2.0 * PI);
        x += 6.0;
    }
    // Cairo draw callbacks cannot propagate Result.
    let _ = cr.fill();
}

fn paint_dot_run_v(
    cr: &cairo::Context,
    x: f64,
    y0: f64,
    y1: f64,
    span: f64,
    color: gdk::RGBA,
    merge: u8,
) {
    let min_y = y0 + span + 2.0;
    let max_y = y1 - span - 2.0;
    if max_y < min_y {
        return;
    }
    let (r, am) = dot_style(merge);
    let cy = (y0 + y1) * 0.5;
    let n = ((cy - min_y) / 6.0).floor() as i32;
    let dot_color = gdk::RGBA::new(
        color.red(),
        color.green(),
        color.blue(),
        color.alpha() * am,
    );
    set_rgba(cr, dot_color);
    cr.new_path();
    for k in -n..=n {
        let y = cy + f64::from(k) * 6.0;
        if y >= min_y - 0.01 && y <= max_y + 0.01 {
            cr.new_sub_path();
            cr.arc(x, y, r, 0.0, 2.0 * PI);
        }
    }
    // Cairo draw callbacks cannot propagate Result.
    let _ = cr.fill();
}

#[allow(clippy::too_many_arguments)]
fn paint_bracket_frame(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    style: BracketStyle,
    color: gdk::RGBA,
    is_nested: bool,
    left_merge: u8,
    right_merge: u8,
    depth: u8,
    grid_origin_x: f64,
) {
    let x0 = 1.5;
    let y0 = 1.5;
    let x1 = (w - 1.5).max(x0 + 2.0);
    let y1 = (h - 1.5).max(y0 + 2.0);

    match style {
        BracketStyle::Tinted => {
            let rad = 6.0_f64.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
            let fill = gdk::RGBA::new(
                color.red(),
                color.green(),
                color.blue(),
                color.alpha() * 0.06,
            );
            set_rgba(cr, fill);
            trace_rounded_rect(cr, x0, y0, x1, y1, rad);
            // Cairo draw callbacks cannot propagate Result.
            let _ = cr.fill();

            let stroke = gdk::RGBA::new(
                color.red(),
                color.green(),
                color.blue(),
                color.alpha() * 0.42,
            );
            set_rgba(cr, stroke);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_dash(&[], 0.0);
            if !is_nested && x1 - x0 > rad * 2.0 {
                cr.set_line_width(1.0);
                cr.new_path();
                cr.move_to(x0 + rad, y0);
                cr.line_to(x1 - rad, y0);
                cr.move_to(x0 + rad, y1);
                cr.line_to(x1 - rad, y1);
                let _ = cr.stroke();
            }
            if left_merge > 0 {
                cr.set_line_width(edge_width(1.0, left_merge));
                cr.new_path();
                cr.arc_negative(x0 + rad, y0 + rad, rad, 1.5 * PI, PI);
                cr.line_to(x0, y1 - rad);
                cr.arc_negative(x0 + rad, y1 - rad, rad, PI, FRAC_PI_2);
                let _ = cr.stroke();
            }
            if right_merge > 0 {
                cr.set_line_width(edge_width(1.0, right_merge));
                cr.new_path();
                cr.arc(x1 - rad, y0 + rad, rad, 1.5 * PI, 2.0 * PI);
                cr.line_to(x1, y1 - rad);
                cr.arc(x1 - rad, y1 - rad, rad, 0.0, FRAC_PI_2);
                let _ = cr.stroke();
            }
        }
        BracketStyle::DottedCorners | BracketStyle::CornersOnly => {
            let rad = 5.0_f64.min((x1 - x0) * 0.25).min((y1 - y0) * 0.30);
            let span = rad + 1.0;

            if style == BracketStyle::DottedCorners {
                // Concentric round dots growing with overlap up to depth 3.
                paint_dot_run_h(
                    cr,
                    grid_origin_x,
                    span,
                    x0,
                    x1,
                    y0,
                    y1,
                    color,
                    depth,
                );
                if left_merge > 0 {
                    paint_dot_run_v(cr, x0, y0, y1, span, color, left_merge);
                }
                if right_merge > 0 {
                    paint_dot_run_v(cr, x1, y0, y1, span, color, right_merge);
                }
            }

            // Rounded corner arcs scaled by consecutive merged bracket count.
            let corner_color = gdk::RGBA::new(
                color.red(),
                color.green(),
                color.blue(),
                color.alpha() * 0.88,
            );
            set_rgba(cr, corner_color);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_dash(&[], 0.0);
            if left_merge > 0 {
                cr.set_line_width(edge_width(1.05, left_merge));
                cr.new_path();
                cr.move_to(x0, y0 + span);
                cr.arc(x0 + rad, y0 + rad, rad, PI, 1.5 * PI);
                cr.line_to(x0 + span, y0);
                cr.new_sub_path();
                cr.move_to(x0 + span, y1);
                cr.arc(x0 + rad, y1 - rad, rad, FRAC_PI_2, PI);
                cr.line_to(x0, y1 - span);
                let _ = cr.stroke();
            }
            if right_merge > 0 {
                cr.set_line_width(edge_width(1.05, right_merge));
                cr.new_path();
                cr.move_to(x1 - span, y0);
                cr.arc(x1 - rad, y0 + rad, rad, 1.5 * PI, 2.0 * PI);
                cr.line_to(x1, y0 + span);
                cr.new_sub_path();
                cr.move_to(x1, y1 - span);
                cr.arc(x1 - rad, y1 - rad, rad, 0.0, FRAC_PI_2);
                cr.line_to(x1 - span, y1);
                let _ = cr.stroke();
            }
        }
    }
}

mod bracket_imp {
    use super::*;

    pub struct BracketFrame {
        pub style: Cell<BracketStyle>,
        pub color: Cell<gdk::RGBA>,
        pub is_nested: Cell<bool>,
        pub depth: Cell<u8>,
        pub left_merge: Cell<u8>,
        pub right_merge: Cell<u8>,
        pub min_height: Cell<i32>,
        pub pad_left: Cell<i32>,
        pub pad_right: Cell<i32>,
        pub child: RefCell<Option<gtk::Widget>>,
    }

    impl Default for BracketFrame {
        fn default() -> Self {
            Self {
                style: Cell::new(BracketStyle::DottedCorners),
                color: Cell::new(rgba(168, 120, 224, 1.0)),
                is_nested: Cell::new(false),
                depth: Cell::new(1),
                left_merge: Cell::new(1),
                right_merge: Cell::new(1),
                min_height: Cell::new(37),
                pad_left: Cell::new(8),
                pad_right: Cell::new(8),
                child: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for BracketFrame {
        const NAME: &'static str = "SelectorBracketFrame";
        type Type = super::BracketFrame;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for BracketFrame {
        fn dispose(&self) {
            replace_child(self.obj().upcast_ref(), &self.child, None);
        }
    }

    impl WidgetImpl for BracketFrame {
        fn measure(
            &self,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let h_pad = self.pad_left.get() + self.pad_right.get();
            match orientation {
                gtk::Orientation::Horizontal => {
                    let (cmin, cnat) = measure_opt(
                        self.child.borrow().as_ref(),
                        orientation,
                        for_size,
                    );
                    (cmin + h_pad, cnat + h_pad, -1, -1)
                }
                _ => {
                    let c_for = if for_size > 0 {
                        (for_size - h_pad).max(1)
                    } else {
                        -1
                    };
                    let (cmin, cnat) = measure_opt(
                        self.child.borrow().as_ref(),
                        orientation,
                        c_for,
                    );
                    let mh = self.min_height.get();
                    (cmin.max(mh), cnat.max(mh), -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let child_ref = self.child.borrow();
            let Some(child) = child_ref.as_ref().filter(|c| c.should_layout())
            else {
                return;
            };
            let pl = self.pad_left.get();
            let pr = self.pad_right.get();
            let cw = (width - pl - pr).max(0);
            child.size_allocate(&gtk::Allocation::new(pl, 0, cw, height), -1);
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let w = f64::from(obj.width());
            let h = f64::from(obj.height());
            if w > 0.0 && h > 0.0 {
                let mut outermost: Option<gtk::Widget> = None;
                let mut cur = obj.parent();
                while let Some(p) = cur {
                    if p.is::<super::BracketFrame>() {
                        outermost = Some(p.clone());
                    }
                    cur = p.parent();
                }
                let grid_origin_x = outermost
                    .and_then(|root| {
                        obj.compute_point(&root, &graphene::Point::zero())
                    })
                    .map(|p| -f64::from(p.x()))
                    .unwrap_or(0.0);
                let rect = graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
                let cr = snapshot.append_cairo(&rect);
                paint_bracket_frame(
                    &cr,
                    w,
                    h,
                    self.style.get(),
                    self.color.get(),
                    self.is_nested.get(),
                    self.left_merge.get(),
                    self.right_merge.get(),
                    self.depth.get(),
                    grid_origin_x,
                );
            }
            self.parent_snapshot(snapshot);
        }
    }
}

glib::wrapper! {
    /// Same-height, single-track grouping frame for nested parentheses.
    pub struct BracketFrame(ObjectSubclass<bracket_imp::BracketFrame>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl BracketFrame {
    pub fn new(
        style: BracketStyle,
        color: gdk::RGBA,
        is_nested: bool,
        min_height: i32,
    ) -> Self {
        let obj: Self = glib::Object::new();
        let imp = obj.imp();
        imp.style.set(style);
        imp.color.set(color);
        imp.is_nested.set(is_nested);
        imp.min_height.set(min_height.max(0));
        obj.set_halign(gtk::Align::Start);
        obj.set_valign(if is_nested {
            gtk::Align::Fill
        } else {
            gtk::Align::Center
        });
        obj
    }

    pub fn set_depth(&self, depth: u8) {
        let clamped = depth.max(1);
        if self.imp().depth.replace(clamped) != clamped {
            self.queue_draw();
        }
    }

    pub fn set_color(&self, color: gdk::RGBA) {
        if self.imp().color.replace(color) != color {
            self.queue_draw();
        }
    }

    pub fn set_left_merge(&self, left: u8) {
        if self.imp().left_merge.replace(left) != left {
            self.queue_draw();
        }
    }

    pub fn set_right_merge(&self, right: u8) {
        if self.imp().right_merge.replace(right) != right {
            self.queue_draw();
        }
    }

    pub fn set_pad_left(&self, left: i32) {
        let clamped = left.max(0);
        if self.imp().pad_left.replace(clamped) != clamped {
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn set_pad_right(&self, right: i32) {
        let clamped = right.max(0);
        if self.imp().pad_right.replace(clamped) != clamped {
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn set_edge_merges(&self, left: u8, right: u8) {
        let imp = self.imp();
        let ch_l = imp.left_merge.replace(left) != left;
        let ch_r = imp.right_merge.replace(right) != right;
        if ch_l || ch_r {
            self.queue_draw();
        }
    }

    pub fn set_padding_h(&self, left: i32, right: i32) {
        let imp = self.imp();
        let nl = left.max(0);
        let nr = right.max(0);
        let ch_l = imp.pad_left.replace(nl) != nl;
        let ch_r = imp.pad_right.replace(nr) != nr;
        if ch_l || ch_r {
            self.queue_resize();
            self.queue_draw();
        }
    }

    pub fn set_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let next = child.map(|w| {
            let widget: gtk::Widget = w.clone().upcast();
            widget.set_valign(gtk::Align::Fill);
            widget
        });
        replace_child(self.upcast_ref(), &self.imp().child, next);
    }
}

/// Wrap `child` in a Version-B `BracketFrame` with an underlined func glyph.
pub fn wrap_in_func_bracket(
    glyph: &str,
    tooltip: &str,
    color: gdk::RGBA,
    child: &impl IsA<gtk::Widget>,
) -> BracketFrame {
    let frame =
        BracketFrame::new(BracketStyle::DottedCorners, color, false, 34);
    frame.set_depth(1);
    frame.set_edge_merges(1, 1);
    frame.set_padding_h(6, 7);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.set_valign(gtk::Align::Fill);
    let rail = gtk::Label::new(Some(glyph));
    rail.add_css_class("tag-nest-rail");
    rail.set_valign(gtk::Align::Center);
    rail.set_tooltip_text(Some(tooltip));
    row.append(&rail);
    row.append(child);
    frame.set_child(Some(&row));
    frame
}

fn sync_inline_entry_width(entry: &gtk::Entry) {
    let text = entry.text();
    let sample = if text.is_empty() { " " } else { text.as_str() };
    let layout = entry.create_pango_layout(Some(sample));
    let (px_w, _) = layout.pixel_size();
    let w = (px_w + 6).clamp(18, 180);
    entry.set_size_request(w, -1);
}

/// Build a borderless, centered, Pango-measured inline `gtk::Entry`.
pub fn make_inline_entry(initial: &str, size_class: &str) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_has_frame(false);
    entry.add_css_class("tag-shape-entry");
    entry.add_css_class(size_class);
    entry.set_width_chars(1);
    entry.set_max_width_chars(1);
    gtk::prelude::EditableExt::set_alignment(&entry, 0.5);
    entry.set_text(initial);
    sync_inline_entry_width(&entry);
    entry.connect_map(|e| sync_inline_entry_width(e));
    entry.connect_changed(|e| sync_inline_entry_width(e));
    entry
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_surface(
        geom: &TagShapeGeom,
        style: &TagShapeStyle,
        w: i32,
        h: i32,
    ) -> (Vec<u8>, usize) {
        let mut surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)
                .expect("create surface");
        let cr = cairo::Context::new(&surface).expect("create context");
        paint_tag_shape(&cr, geom, style, HoverState::None);
        drop(cr);
        let stride = surface.stride() as usize;
        let data = surface.data().expect("surface data").to_vec();
        (data, stride)
    }

    fn px_argb(data: &[u8], stride: usize, x: i32, y: i32) -> (u8, u8, u8, u8) {
        let off = y as usize * stride + x as usize * 4;
        let v = u32::from_ne_bytes([
            data[off],
            data[off + 1],
            data[off + 2],
            data[off + 3],
        ]);
        ((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn geom_matches_svg_40px_and_24px_proportions() {
        let m40 = TagShapeMetrics::for_base_height(40.0);
        assert!(approx(m40.chamfer_dx, 14.0));
        assert!(approx(m40.chamfer_dy, 13.0));
        assert!(approx(m40.slot_cx_offset, 16.0));
        assert!(approx(m40.slot_w, 5.0));
        assert!(approx(m40.slot_h, 10.0));
        assert!(approx(m40.notch_r, 7.0));
        assert!(approx(m40.dot_r, 2.6));
        assert!(approx(m40.right_r, 8.0));

        let m24 = TagShapeMetrics::for_base_height(24.0);
        assert!(approx(m24.scale, 0.6));
        assert!(approx(m24.chamfer_dx, 8.4));
        assert!(approx(m24.notch_r, 4.2));
        assert!(approx(m24.right_r, 4.8));

        let g40 = TagShapeGeom::compute(
            TagShapeKind::Tag,
            207.0,
            43.0,
            40.0,
            125.5,
            false,
            false,
        );
        assert_eq!(g40.dot_ys.len(), 2);
        assert!(approx(g40.dot_ys[0], 16.5));
        assert!(approx(g40.dot_ys[1], 26.5));
    }

    #[test]
    fn geom_multiline_keeps_notch_radius_and_two_dots() {
        let g = TagShapeGeom::compute(
            TagShapeKind::Tag,
            220.0,
            84.0,
            26.0,
            90.0,
            false,
            false,
        );
        let m26 = TagShapeMetrics::for_base_height(26.0);
        assert!(approx(g.metrics.notch_r, m26.notch_r));
        assert_eq!(g.dot_ys.len(), 2, "got {:?}", g.dot_ys);
        assert!(g.dot_r >= m26.dot_r);
        let lo = g.y0 + g.metrics.notch_r;
        let hi = g.y1 - g.metrics.notch_r;
        for &dy in &g.dot_ys {
            assert!(dy - g.dot_r >= lo, "dot too high: {dy}");
            assert!(dy + g.dot_r <= hi, "dot too low: {dy}");
        }
    }

    #[test]
    fn paint_tag_punches_transparent_holes_and_chamfer() {
        let pal = TagShapePalette::dark();
        let style = solid(pal.chip_fill, pal.chip_hover);
        let geom = TagShapeGeom::compute(
            TagShapeKind::Tag,
            210.0,
            43.0,
            40.0,
            125.5,
            false,
            false,
        );
        let (data, stride) = render_surface(&geom, &style, 210, 43);

        // Interior of Type pocket and Label pocket are opaque.
        assert_eq!(px_argb(&data, stride, 70, 21).0, 255);
        assert_eq!(px_argb(&data, stride, 170, 21).0, 255);
        // Outside left chamfer corner is transparent.
        assert_eq!(px_argb(&data, stride, 2, 2).0, 0);
        // Left vertical slot center is punched transparent.
        let slot_x = (geom.x0 + geom.metrics.slot_cx_offset).round() as i32;
        assert_eq!(px_argb(&data, stride, slot_x, 21).0, 0);
        // Top and bottom notch centers are transparent.
        let sx = geom.split_x.round() as i32;
        assert_eq!(px_argb(&data, stride, sx, 3).0, 0);
        assert_eq!(px_argb(&data, stride, sx, 39).0, 0);
        // Perforation dot centers are punched transparent.
        for &dy in &geom.dot_ys {
            assert_eq!(px_argb(&data, stride, sx, dy.round() as i32).0, 0);
        }
    }

    #[test]
    fn paint_type_and_label_right_left_edges_are_transparent_cutouts() {
        let pal = TagShapePalette::dark();
        let style = solid(pal.chip_fill, pal.chip_hover);
        let g_type = TagShapeGeom::compute(
            TagShapeKind::Type,
            100.0,
            43.0,
            40.0,
            0.0,
            false,
            false,
        );
        let (dt, st) = render_surface(&g_type, &style, 100, 43);
        assert_eq!(px_argb(&dt, st, 50, 21).0, 255);
        // Top-right and bottom-right quarter-circle notches are transparent.
        assert_eq!(px_argb(&dt, st, 97, 3).0, 0);
        assert_eq!(px_argb(&dt, st, 97, 39).0, 0);
        for &dy in &g_type.dot_ys {
            assert_eq!(px_argb(&dt, st, 98, dy.round() as i32).0, 0);
        }

        let g_lbl = TagShapeGeom::compute(
            TagShapeKind::Label,
            90.0,
            43.0,
            40.0,
            0.0,
            false,
            false,
        );
        let (dl, sl) = render_surface(&g_lbl, &style, 90, 43);
        assert_eq!(px_argb(&dl, sl, 45, 21).0, 255);
        // Top-left and bottom-left quarter-circle notches are transparent.
        assert_eq!(px_argb(&dl, sl, 3, 3).0, 0);
        assert_eq!(px_argb(&dl, sl, 3, 39).0, 0);
        for &dy in &g_lbl.dot_ys {
            assert_eq!(px_argb(&dl, sl, 2, dy.round() as i32).0, 0);
        }
    }

    #[test]
    fn paint_stroke_draws_outline_only_when_configured() {
        let pal = TagShapePalette::dark();
        let geom = TagShapeGeom::compute(
            TagShapeKind::Tag,
            160.0,
            43.0,
            40.0,
            100.0,
            false,
            false,
        );
        let plain = pal.default_chip();
        let accented = TagShapeStyle {
            stroke: Some(StrokeStyle {
                color: rgba(255, 0, 0, 1.0),
                width: 2.0,
                dash: StrokeDash::Solid,
                stroke_outer: true,
                stroke_holes: false,
            }),
            ..plain
        };
        let (dp, sp) = render_surface(&geom, &plain, 160, 43);
        let (da, sa) = render_surface(&geom, &accented, 160, 43);
        // Pixel right outside the fill edge (y=0, x=60) catches stroke only.
        let before = px_argb(&dp, sp, 60, 0);
        let after = px_argb(&da, sa, 60, 0);
        assert_eq!(before.0, 0, "unstroked outer row should be transparent");
        assert!(after.0 > 0 && after.1 > 0 && after.2 < 40, "got {after:?}");
        // Center of the stroke along y=1 is strongly opaque red.
        let mid = px_argb(&da, sa, 60, 1);
        assert!(mid.0 > 200 && mid.1 > 200 && mid.2 < 40, "got {mid:?}");
    }

    #[test]
    fn paint_transparent_outline_strokes_outer_and_inner_holes() {
        let style = TagShapePalette::dark().outline_default();
        let geom = TagShapeGeom::compute(
            TagShapeKind::Tag,
            160.0,
            43.0,
            40.0,
            100.0,
            false,
            false,
        );
        let (data, stride) = render_surface(&geom, &style, 160, 43);
        // Interior pocket stays completely transparent.
        assert_eq!(px_argb(&data, stride, 70, 21).0, 0);
        // Outer top edge is stroked.
        assert!(px_argb(&data, stride, 60, 1).0 > 0);
        // Left slot hole perimeter is stroked while its center stays empty.
        assert!(px_argb(&data, stride, 15, 21).0 > 0);
        assert_eq!(px_argb(&data, stride, 17, 21).0, 0);
        // Center perforation dot perimeter is stroked.
        let dot_edge = px_argb(&data, stride, 102, 16)
            .0
            .max(px_argb(&data, stride, 103, 16).0);
        assert!(dot_edge > 0, "expected perforation dot outline");
    }

    #[test]
    fn paint_holes_only_leaves_outer_edge_unstroked() {
        let pal = TagShapePalette::dark();
        let style = pal.selected_blue_holes_only(true);
        let geom = TagShapeGeom::compute(
            TagShapeKind::Tag,
            160.0,
            43.0,
            40.0,
            100.0,
            false,
            false,
        );
        let (data, stride) = render_surface(&geom, &style, 160, 43);
        assert_eq!(px_argb(&data, stride, 60, 0).0, 0);
        assert!(px_argb(&data, stride, 15, 21).0 > 0);
    }

    #[test]
    fn paint_head_child_suppresses_left_slot_cutout() {
        let pal = TagShapePalette::dark();
        let style = solid(pal.chip_fill, pal.chip_hover);
        let geom = TagShapeGeom::compute(
            TagShapeKind::Tag,
            210.0,
            43.0,
            40.0,
            125.5,
            true,
            false,
        );
        let (data, stride) = render_surface(&geom, &style, 210, 43);
        let slot_x = (geom.x0 + geom.metrics.slot_cx_offset).round() as i32;
        assert_eq!(px_argb(&data, stride, slot_x, 21).0, 255);
        // Perforation dot centers remain punched transparent.
        let sx = geom.split_x.round() as i32;
        for &dy in &geom.dot_ys {
            assert_eq!(px_argb(&data, stride, sx, dy.round() as i32).0, 0);
        }
    }

    #[test]
    fn paint_chain_tag_and_chain_type_unified() {
        let pal = TagShapePalette::dark();
        let style = solid(pal.chip_fill, pal.chip_hover);
        let g_ct = TagShapeGeom::compute_chain(
            TagShapeKind::ChainTag,
            260.0,
            43.0,
            40.0,
            &[90.0, 180.0],
            false,
        );
        let (dct, sct) = render_surface(&g_ct, &style, 260, 43);
        assert_eq!(px_argb(&dct, sct, 55, 21).0, 255);
        assert_eq!(px_argb(&dct, sct, 135, 21).0, 255);
        assert_eq!(px_argb(&dct, sct, 225, 21).0, 255);
        let slot_x = (g_ct.x0 + g_ct.metrics.slot_cx_offset).round() as i32;
        assert_eq!(px_argb(&dct, sct, slot_x, 21).0, 0);
        for &sx in &g_ct.split_xs {
            let sxi = sx.round() as i32;
            assert_eq!(px_argb(&dct, sct, sxi, 3).0, 0);
            assert_eq!(px_argb(&dct, sct, sxi, 39).0, 0);
            for &dy in &g_ct.dot_ys {
                assert_eq!(px_argb(&dct, sct, sxi, dy.round() as i32).0, 0);
            }
        }
        // Right rounded cap keeps midpoint opaque.
        assert_eq!(px_argb(&dct, sct, 256, 21).0, 255);

        let g_cty = TagShapeGeom::compute_chain(
            TagShapeKind::ChainType,
            240.0,
            43.0,
            40.0,
            &[85.0, 165.0],
            false,
        );
        let (dcty, scty) = render_surface(&g_cty, &style, 240, 43);
        assert_eq!(px_argb(&dcty, scty, 237, 3).0, 0);
        for &dy in &g_cty.dot_ys {
            assert_eq!(px_argb(&dcty, scty, 238, dy.round() as i32).0, 0);
        }
    }

    #[test]
    fn paint_half_edit_keeps_edited_half_transparent() {
        let pal = TagShapePalette::dark();
        let geom = TagShapeGeom::compute(
            TagShapeKind::Tag,
            200.0,
            43.0,
            40.0,
            100.0,
            false,
            false,
        );
        let edit_ty = solid(pal.chip_fill, pal.chip_hover)
            .with_half_edit(HalfEditMode::EditType, pal.half_edit_stroke());
        let (dt, st) = render_surface(&geom, &edit_ty, 200, 43);
        assert_eq!(px_argb(&dt, st, 60, 21).0, 0);
        assert_eq!(px_argb(&dt, st, 150, 21).0, 255);

        let edit_lbl = solid(pal.chip_fill, pal.chip_hover)
            .with_half_edit(HalfEditMode::EditLabel, pal.half_edit_stroke());
        let (dl, sl) = render_surface(&geom, &edit_lbl, 200, 43);
        assert_eq!(px_argb(&dl, sl, 60, 21).0, 255);
        assert_eq!(px_argb(&dl, sl, 150, 21).0, 0);
    }

    #[test]
    fn paint_multi_label_tag_opens_middle_circle_on_label_side() {
        let pal = TagShapePalette::dark();
        let style = solid(pal.chip_fill, pal.chip_hover);
        let geom = TagShapeGeom::compute_multi_label(
            220.0,
            55.0,
            25.0,
            96.0,
            &[(1.5, 26.5), (28.5, 53.5)],
            false,
        );
        let (data, stride) = render_surface(&geom, &style, 220, 55);
        // Type interior (vertically centered) is opaque.
        assert_eq!(px_argb(&data, stride, 55, 27).0, 255);
        // Both Label tab interiors are opaque.
        assert_eq!(px_argb(&data, stride, 160, 14).0, 255);
        assert_eq!(px_argb(&data, stride, 160, 41).0, 255);
        // Horizontal slit between labels on the Label side is transparent.
        assert_eq!(px_argb(&data, stride, 160, 27).0, 0);
        // Middle circle center at (split_x, y_mid) is transparent.
        assert_eq!(px_argb(&data, stride, 96, 27).0, 0);
        // Type bridge just left of the middle circle stays opaque.
        assert_eq!(px_argb(&data, stride, 88, 27).0, 255);
        // Perforation dot centers in both bands are transparent.
        for &(by0, by1) in &geom.label_bands {
            for dy in compute_dot_ys(by0, by1, &geom.metrics) {
                assert_eq!(px_argb(&data, stride, 96, dy.round() as i32).0, 0);
            }
        }
    }
}
