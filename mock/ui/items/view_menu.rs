use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use super::super::{clear, on_click, set_class, Ctx, Tx};
use crate::app::Msg;
use crate::model::view_prefs::{
    clamp_thumb_text_font_size, column_title, normalize_list_columns,
    step_thumb_text_font_size, CardSize, DEFAULT_LIST_COLUMNS,
    THUMB_TEXT_FONT_SIZE_DEFAULT, THUMB_TEXT_FONT_SIZE_MAX,
    THUMB_TEXT_FONT_SIZE_MIN,
};

#[cfg(test)]
pub fn slider_long_mark_index() -> usize {
    CardSize::IconLarge.slider_index()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::items) enum MiniIndicatorShape {
    Circle,
    DownTriangle,
}

pub(in crate::ui::items) fn mini_indicator_shape(
    list_view: bool,
) -> MiniIndicatorShape {
    if list_view {
        MiniIndicatorShape::DownTriangle
    } else {
        MiniIndicatorShape::Circle
    }
}

pub(in crate::ui::items) fn mini_tick_height(is_long: bool) -> f64 {
    if is_long {
        4.0
    } else {
        2.5
    }
}

pub(in crate::ui::items) fn mini_indicator_center_y() -> f64 {
    2.2
}

pub(in crate::ui::items) fn badge_anchor_ratio(list_view: bool) -> f64 {
    if list_view {
        3.5 / 6.0
    } else {
        4.5 / 8.0
    }
}

pub(in crate::ui::items) fn compute_badge_x(
    ov_width: i32,
    badge_width: i32,
    ratio: f64,
) -> i32 {
    let track_start = 10.0;
    let track_span = (f64::from(ov_width) - 20.0).max(1.0);
    let center_x = track_start + track_span * ratio;
    let raw_x = (center_x - f64::from(badge_width) * 0.5).round() as i32;
    let max_x = (ov_width - badge_width).max(0);
    raw_x.clamp(0, max_x)
}

pub(in crate::ui::items) fn mini_slider_right_reserve(
    list_view: bool,
    show_thumb_font: bool,
) -> i32 {
    let base = if list_view { 92 } else { 52 };
    if show_thumb_font {
        base + 76
    } else {
        base
    }
}

struct MenuState {
    collapsed: Cell<bool>,
    bar_hovered: Cell<bool>,
    list_view: Cell<bool>,
    grid_size: Cell<CardSize>,
    list_size: Cell<CardSize>,
    thumb_text_font_size: Cell<u16>,
    columns: RefCell<Vec<String>>,
    syncing: Cell<bool>,
    initialized: Cell<bool>,
}

pub(in crate::ui::items) fn chevron_is_hovered(
    collapsed: bool,
    btn_prelight: bool,
    bar_hovered: bool,
) -> bool {
    btn_prelight || (collapsed && bar_hovered)
}

pub(in crate::ui::items) struct ViewMenu {
    pub bar: gtk::Box,
    controls: gtk::Box,
    view_toggle: gtk::Button,
    slider_overlay: gtk::Overlay,
    slider: gtk::Scale,
    size_badge: gtk::Box,
    size_icon: gtk::Image,
    size_label: gtk::Label,
    mini_slider: gtk::DrawingArea,
    thumb_font_box: gtk::Box,
    thumb_font_dec: gtk::Button,
    thumb_font_inc: gtk::Button,
    columns_btn: gtk::Button,
    toggle_btn: gtk::Button,
    chevron: gtk::DrawingArea,
    state: Rc<MenuState>,
}

fn stroke_chevron_path(
    cr: &gtk::cairo::Context,
    width: i32,
    height: i32,
    collapsed: bool,
) {
    let w = f64::from(width);
    let h = f64::from(height);
    let pad_y = if collapsed { 1.4 } else { 2.0 };
    let (x0, x_mid, x1) = (4.0, w * 0.5, (w - 4.0).max(4.0));
    let (y_start, y_tip) = if collapsed {
        (pad_y, (h - pad_y).max(pad_y))
    } else {
        ((h - pad_y).max(pad_y), pad_y)
    };
    cr.move_to(x0, y_start);
    cr.line_to(x_mid, y_tip);
    cr.line_to(x1, y_start);
}

fn draw_toggle_chevron(
    cr: &gtk::cairo::Context,
    fg: gdk::RGBA,
    width: i32,
    height: i32,
    collapsed: bool,
    hovered: bool,
) {
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    if hovered {
        for (alpha, line_w) in [(0.22, 4.2), (0.42, 2.8), (0.98, 1.7)] {
            cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
            cr.set_line_width(line_w);
            stroke_chevron_path(cr, width, height, collapsed);
            // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
            let _ = cr.stroke();
        }
        return;
    }
    cr.set_source_rgba(
        f64::from(fg.red()),
        f64::from(fg.green()),
        f64::from(fg.blue()),
        0.72 * f64::from(fg.alpha()),
    );
    cr.set_line_width(1.8);
    stroke_chevron_path(cr, width, height, collapsed);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.stroke();
}

fn build_chevron_widget(
    toggle_btn: &gtk::Button,
    state: &Rc<MenuState>,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_widget_name("items-view-menu-chevron");
    area.set_content_width(32);
    area.set_content_height(10);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    let btn_weak = toggle_btn.downgrade();
    let st = state.clone();
    area.set_draw_func(move |area, cr, w, h| {
        let btn_prelight = btn_weak.upgrade().is_some_and(|b| {
            b.state_flags().contains(gtk::StateFlags::PRELIGHT)
        });
        let hovered = chevron_is_hovered(
            st.collapsed.get(),
            btn_prelight,
            st.bar_hovered.get(),
        );
        draw_toggle_chevron(
            cr,
            area.color(),
            w,
            h,
            st.collapsed.get(),
            hovered,
        );
    });
    let area_weak = area.downgrade();
    toggle_btn.connect_state_flags_changed(move |_, _| {
        if let Some(a) = area_weak.upgrade() {
            a.queue_draw();
        }
    });
    area
}

#[allow(clippy::too_many_arguments)]
fn draw_mini_slider(
    cr: &gtk::cairo::Context,
    fg: gdk::RGBA,
    width: i32,
    height: i32,
    steps: usize,
    active_idx: usize,
    long_idx: usize,
    list_view: bool,
) {
    let start = 10.0;
    let span = (f64::from(width) - 20.0).max(1.0);
    let y_bot = f64::from(height);
    let (r, g, b, base_a) = (
        f64::from(fg.red()),
        f64::from(fg.green()),
        f64::from(fg.blue()),
        f64::from(fg.alpha()),
    );
    cr.set_line_width(1.0);
    for idx in 0..=steps {
        let frac = if steps == 0 {
            0.0
        } else {
            idx as f64 / steps as f64
        };
        let x = (start + span * frac).round() + 0.5;
        let tick_h = mini_tick_height(idx == long_idx);
        let alpha = if idx == long_idx { 0.36 } else { 0.22 } * base_a;
        cr.set_source_rgba(r, g, b, alpha);
        cr.move_to(x, y_bot);
        cr.line_to(x, (y_bot - tick_h).max(0.0));
        // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
        let _ = cr.stroke();
    }
    let active_frac = if steps == 0 {
        0.0
    } else {
        active_idx.min(steps) as f64 / steps as f64
    };
    let dot_x = start + span * active_frac;
    cr.set_source_rgba(r, g, b, 0.62 * base_a);
    match mini_indicator_shape(list_view) {
        MiniIndicatorShape::Circle => {
            let dot_y = mini_indicator_center_y();
            cr.arc(dot_x, dot_y, 1.9, 0.0, std::f64::consts::TAU);
        }
        MiniIndicatorShape::DownTriangle => {
            cr.move_to(dot_x - 2.3, 0.5);
            cr.line_to(dot_x + 2.3, 0.5);
            cr.line_to(dot_x, 4.3);
            cr.close_path();
        }
    }
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.fill();
}

fn build_mini_slider_widget(state: &Rc<MenuState>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_widget_name("items-view-menu-mini-slider");
    area.set_hexpand(true);
    area.set_valign(gtk::Align::End);
    area.set_content_height(7);
    area.set_can_target(false);
    area.set_visible(false);
    area.set_margin_end(mini_slider_right_reserve(false, false));
    let st = state.clone();
    area.set_draw_func(move |area, cr, w, h| {
        let list_view = st.list_view.get();
        let steps = if list_view {
            CardSize::LIST_ALL.len() - 1
        } else {
            CardSize::GRID_ALL.len() - 1
        };
        let active = if list_view {
            st.list_size.get().slider_index()
        } else {
            st.grid_size.get().slider_index()
        };
        let long_idx = CardSize::IconLarge.slider_index();
        draw_mini_slider(
            cr,
            area.color(),
            w,
            h,
            steps,
            active,
            long_idx,
            list_view,
        );
    });
    area
}

fn configure_slider_marks(slider: &gtk::Scale, list_view: bool) {
    slider.clear_marks();
    let max = if list_view {
        CardSize::LIST_ALL.len() - 1
    } else {
        CardSize::GRID_ALL.len() - 1
    };
    slider.set_range(0.0, max as f64);
    slider.set_increments(1.0, 1.0);
    for idx in 0..=max {
        slider.add_mark(idx as f64, gtk::PositionType::Bottom, None);
    }
}

fn sync_size_badge(
    icon: &gtk::Image,
    label: &gtk::Label,
    badge: &gtk::Box,
    size: CardSize,
) {
    icon.set_icon_name(Some(size.kind_icon_name()));
    label.set_text(size.compact_label());
    badge.set_tooltip_text(Some(size.label()));
}

fn sync_thumb_font_controls(
    font_box: &gtk::Box,
    dec: &gtk::Button,
    inc: &gtk::Button,
    size: CardSize,
    font_size: u16,
) {
    let clamped = clamp_thumb_text_font_size(font_size);
    font_box.set_visible(size.is_thumbnail());
    dec.set_sensitive(clamped > THUMB_TEXT_FONT_SIZE_MIN);
    inc.set_sensitive(clamped < THUMB_TEXT_FONT_SIZE_MAX);
    let dec_tip = format!("テキストサムネイルの文字を小さく ({clamped}px)");
    let inc_tip = format!("テキストサムネイルの文字を大きく ({clamped}px)");
    dec.set_tooltip_text(Some(&dec_tip));
    inc.set_tooltip_text(Some(&inc_tip));
}

fn build_thumb_font_controls() -> (gtk::Box, gtk::Button, gtk::Button) {
    let font_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    font_box.set_widget_name("items-thumb-font-box");
    font_box.set_valign(gtk::Align::Center);
    font_box.set_visible(false);

    let dec = gtk::Button::with_label("A−");
    dec.set_widget_name("items-thumb-font-dec");
    dec.add_css_class("flat");
    dec.set_focus_on_click(false);
    dec.set_valign(gtk::Align::Center);

    let inc = gtk::Button::with_label("A＋");
    inc.set_widget_name("items-thumb-font-inc");
    inc.add_css_class("flat");
    inc.set_focus_on_click(false);
    inc.set_valign(gtk::Align::Center);

    font_box.append(&dec);
    font_box.append(&inc);
    sync_thumb_font_controls(
        &font_box,
        &dec,
        &inc,
        CardSize::default(),
        THUMB_TEXT_FONT_SIZE_DEFAULT,
    );
    (font_box, dec, inc)
}

fn move_column(cols: &[String], idx: usize, delta: isize) -> Vec<String> {
    let next_idx = idx as isize + delta;
    if idx == 0 || next_idx < 1 || next_idx as usize >= cols.len() {
        return cols.to_vec();
    }
    let mut out = cols.to_vec();
    out.swap(idx, next_idx as usize);
    normalize_list_columns(&out)
}

fn remove_column(cols: &[String], target: &str) -> Vec<String> {
    if target == "name" {
        return cols.to_vec();
    }
    let out: Vec<String> = cols
        .iter()
        .filter(|c| c.as_str() != target)
        .cloned()
        .collect();
    normalize_list_columns(&out)
}

fn add_column(cols: &[String], col_id: &str) -> Vec<String> {
    let mut out = cols.to_vec();
    out.push(col_id.to_string());
    normalize_list_columns(&out)
}

fn candidate_columns(
    ctx: &Ctx,
    active: &[String],
    filter: &str,
) -> Vec<String> {
    let used: HashSet<&str> = active.iter().map(String::as_str).collect();
    let needle = filter.trim().to_ascii_lowercase();
    let mut all = Vec::new();
    let mut seen = HashSet::new();
    for base in &DEFAULT_LIST_COLUMNS[1..] {
        if seen.insert((*base).to_string()) {
            all.push((*base).to_string());
        }
    }
    for name in ctx.db.all_type_names() {
        let low = name.trim().to_ascii_lowercase();
        if !low.is_empty() && low != "name" && seen.insert(low.clone()) {
            all.push(low);
        }
    }
    all.into_iter()
        .filter(|c| !used.contains(c.as_str()))
        .filter(|c| needle.is_empty() || c.contains(&needle))
        .collect()
}

fn emit_column_edit(
    panel_box: &gtk::Box,
    cols: &Rc<RefCell<Vec<String>>>,
    ctx: &Ctx,
    filter: &str,
    next: Vec<String>,
) {
    *cols.borrow_mut() = next.clone();
    ctx.tx.emit(Msg::SetListColumns(next));
    populate_columns_panel(panel_box, cols, ctx, filter);
}

fn col_action_btn(
    icon: &str,
    name: &str,
    sensitive: bool,
    on_click: impl Fn() + 'static,
) -> gtk::Button {
    let btn = gtk::Button::from_icon_name(icon);
    btn.add_css_class("flat");
    btn.set_sensitive(sensitive);
    btn.set_widget_name(name);
    btn.connect_clicked(move |_| on_click());
    btn
}

fn build_column_row(
    panel_box: &gtk::Box,
    cols: &Rc<RefCell<Vec<String>>>,
    ctx: &Ctx,
    filter: &str,
    idx: usize,
    total: usize,
    col_id: &str,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let label = gtk::Label::new(Some(&column_title(col_id)));
    label.set_halign(gtk::Align::Start);
    label.set_hexpand(true);
    row.append(&label);
    if col_id == "name" {
        return row;
    }

    let (pb, cs, c_ctx, f_str) = (
        panel_box.clone(),
        cols.clone(),
        ctx.clone(),
        filter.to_string(),
    );
    row.append(&col_action_btn(
        "go-up-symbolic",
        &format!("col-up-{col_id}"),
        idx > 1,
        move || {
            let next = move_column(&cs.borrow(), idx, -1);
            emit_column_edit(&pb, &cs, &c_ctx, &f_str, next);
        },
    ));

    let (pb, cs, c_ctx, f_str) = (
        panel_box.clone(),
        cols.clone(),
        ctx.clone(),
        filter.to_string(),
    );
    row.append(&col_action_btn(
        "go-down-symbolic",
        &format!("col-down-{col_id}"),
        idx + 1 < total,
        move || {
            let next = move_column(&cs.borrow(), idx, 1);
            emit_column_edit(&pb, &cs, &c_ctx, &f_str, next);
        },
    ));

    let (pb, cs, c_ctx, f_str, id_own) = (
        panel_box.clone(),
        cols.clone(),
        ctx.clone(),
        filter.to_string(),
        col_id.to_string(),
    );
    row.append(&col_action_btn(
        "window-close-symbolic",
        &format!("col-remove-{col_id}"),
        true,
        move || {
            let next = remove_column(&cs.borrow(), &id_own);
            emit_column_edit(&pb, &cs, &c_ctx, &f_str, next);
        },
    ));
    row
}

fn populate_columns_panel(
    panel_box: &gtk::Box,
    cols: &Rc<RefCell<Vec<String>>>,
    ctx: &Ctx,
    filter: &str,
) {
    clear(panel_box);
    let current = cols.borrow().clone();

    let heading = gtk::Label::new(Some("表示列（詳細リスト）"));
    heading.add_css_class("dim-label");
    heading.set_halign(gtk::Align::Start);
    panel_box.append(&heading);

    for (idx, col_id) in current.iter().enumerate() {
        let row = build_column_row(
            panel_box,
            cols,
            ctx,
            filter,
            idx,
            current.len(),
            col_id,
        );
        panel_box.append(&row);
    }

    panel_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let add_label = gtk::Label::new(Some("列を追加"));
    add_label.add_css_class("dim-label");
    add_label.set_halign(gtk::Align::Start);
    panel_box.append(&add_label);

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Type 名で絞り込み / 追加"));
    search.set_text(filter);
    search.set_position(-1);
    let (pb, cs, c_ctx) = (panel_box.clone(), cols.clone(), ctx.clone());
    search.connect_search_changed(move |entry| {
        populate_columns_panel(&pb, &cs, &c_ctx, &entry.text());
    });
    panel_box.append(&search);

    let candidates_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let cands = candidate_columns(ctx, &current, filter);
    for cand in cands.iter().take(12) {
        let btn =
            gtk::Button::with_label(&format!("＋ {}", column_title(cand)));
        btn.add_css_class("flat");
        btn.set_halign(gtk::Align::Fill);
        btn.set_widget_name(&format!("col-add-{cand}"));
        let (pb, cs, c_ctx, f_str, id_own) = (
            panel_box.clone(),
            cols.clone(),
            ctx.clone(),
            filter.to_string(),
            cand.clone(),
        );
        btn.connect_clicked(move |_| {
            let next = add_column(&cs.borrow(), &id_own);
            emit_column_edit(&pb, &cs, &c_ctx, &f_str, next);
        });
        candidates_box.append(&btn);
    }
    let trimmed = filter.trim().to_ascii_lowercase();
    if !trimmed.is_empty()
        && !current.contains(&trimmed)
        && !cands.contains(&trimmed)
    {
        let custom = gtk::Button::with_label(&format!("＋ {trimmed} を追加"));
        custom.add_css_class("flat");
        custom.set_widget_name("col-add-custom");
        let (pb, cs, c_ctx, id_own) =
            (panel_box.clone(), cols.clone(), ctx.clone(), trimmed);
        custom.connect_clicked(move |_| {
            let next = add_column(&cs.borrow(), &id_own);
            emit_column_edit(&pb, &cs, &c_ctx, "", next);
        });
        candidates_box.append(&custom);
    }

    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_min_content_height(140);
    scroller.set_max_content_height(220);
    scroller.set_child(Some(&candidates_box));
    panel_box.append(&scroller);
}

impl ViewMenu {
    pub fn new(ctx: &Ctx) -> Self {
        let state = Rc::new(MenuState {
            collapsed: Cell::new(false),
            bar_hovered: Cell::new(false),
            list_view: Cell::new(false),
            grid_size: Cell::new(CardSize::default()),
            list_size: Cell::new(CardSize::default()),
            thumb_text_font_size: Cell::new(THUMB_TEXT_FONT_SIZE_DEFAULT),
            columns: RefCell::new(
                DEFAULT_LIST_COLUMNS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            ),
            syncing: Cell::new(false),
            initialized: Cell::new(false),
        });

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.set_widget_name("items-view-menu");
        bar.add_css_class("items-view-menu");
        bar.set_hexpand(true);
        bar.set_halign(gtk::Align::Fill);

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        controls.set_widget_name("items-view-menu-controls");
        controls.set_hexpand(true);

        let view_toggle = gtk::Button::from_icon_name("view-list-symbolic");
        view_toggle.set_widget_name("items-view-toggle");
        view_toggle.add_css_class("flat");
        view_toggle.set_tooltip_text(Some("一覧表示切替"));
        view_toggle.set_focus_on_click(false);
        view_toggle.set_valign(gtk::Align::Center);
        on_click(&view_toggle, &ctx.tx, Msg::ToggleView);

        let slider_overlay = gtk::Overlay::new();
        slider_overlay.set_widget_name("items-size-slider-overlay");
        slider_overlay.set_hexpand(true);
        slider_overlay.set_margin_end(12);
        slider_overlay.set_valign(gtk::Align::Center);

        let slider = gtk::Scale::with_range(
            gtk::Orientation::Horizontal,
            0.0,
            (CardSize::GRID_ALL.len() - 1) as f64,
            1.0,
        );
        slider.set_widget_name("items-size-slider");
        slider.set_draw_value(false);
        slider.set_round_digits(0);
        slider.set_hexpand(true);
        slider.set_valign(gtk::Align::Center);
        slider.set_focus_on_click(false);
        configure_slider_marks(&slider, false);

        let size_badge = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        size_badge.set_widget_name("items-size-badge");
        size_badge.add_css_class("items-size-badge");
        size_badge.set_halign(gtk::Align::Start);
        size_badge.set_valign(gtk::Align::Start);
        size_badge.set_can_target(false);

        let size_icon = gtk::Image::new();
        size_icon.set_widget_name("items-size-icon");
        size_icon.set_pixel_size(13);
        size_icon.set_size_request(13, 13);
        size_icon.set_valign(gtk::Align::Center);

        let size_label = gtk::Label::new(None);
        size_label.set_widget_name("items-size-label");
        size_label.add_css_class("dim-label");
        size_label.set_single_line_mode(true);
        size_label.set_valign(gtk::Align::Center);

        size_badge.append(&size_icon);
        size_badge.append(&size_label);
        sync_size_badge(
            &size_icon,
            &size_label,
            &size_badge,
            CardSize::default(),
        );

        slider_overlay.set_child(Some(&slider));
        slider_overlay.add_overlay(&size_badge);
        slider_overlay.set_measure_overlay(&size_badge, false);
        let (badge_pos_ref, state_pos) = (size_badge.clone(), state.clone());
        slider_overlay.connect_get_child_position(move |ov, widget| {
            if widget != badge_pos_ref.upcast_ref::<gtk::Widget>() {
                return None;
            }
            let ov_w = ov.width();
            if ov_w <= 0 {
                return None;
            }
            let (_, badge_w, _, _) =
                widget.measure(gtk::Orientation::Horizontal, -1);
            let (_, badge_h, _, _) =
                widget.measure(gtk::Orientation::Vertical, -1);
            let w = badge_w.max(1).min(ov_w);
            let h = badge_h.max(16);
            let x = compute_badge_x(
                ov_w,
                w,
                badge_anchor_ratio(state_pos.list_view.get()),
            );
            Some(gdk::Rectangle::new(x, 2, w, h))
        });

        let (thumb_font_box, thumb_font_dec, thumb_font_inc) =
            build_thumb_font_controls();

        let columns_btn = gtk::Button::from_icon_name("view-list-symbolic");
        columns_btn.set_widget_name("items-columns-btn");
        columns_btn.add_css_class("flat");
        columns_btn.set_tooltip_text(Some("表示列を設定"));
        columns_btn.set_focus_on_click(false);
        columns_btn.set_valign(gtk::Align::Center);
        columns_btn.set_visible(false);

        let mini_slider = build_mini_slider_widget(&state);

        let toggle_btn = gtk::Button::new();
        toggle_btn.set_widget_name("items-view-menu-toggle");
        toggle_btn.add_css_class("flat");
        toggle_btn.add_css_class("items-view-menu-toggle");
        toggle_btn.set_tooltip_text(Some("表示メニューを閉じる"));
        toggle_btn.set_focus_on_click(false);
        toggle_btn.set_valign(gtk::Align::Center);
        toggle_btn.set_halign(gtk::Align::End);
        let chevron = build_chevron_widget(&toggle_btn, &state);
        toggle_btn.set_child(Some(&chevron));

        controls.append(&slider_overlay);
        controls.append(&thumb_font_box);
        controls.append(&columns_btn);
        controls.append(&view_toggle);
        bar.append(&controls);
        bar.append(&mini_slider);
        bar.append(&toggle_btn);

        let menu = Self {
            bar,
            controls,
            view_toggle,
            slider_overlay,
            slider,
            size_badge,
            size_icon,
            size_label,
            mini_slider,
            thumb_font_box,
            thumb_font_dec,
            thumb_font_inc,
            columns_btn,
            toggle_btn,
            chevron,
            state,
        };
        menu.wire_controls(ctx);
        menu
    }

    fn wire_controls(&self, ctx: &Ctx) {
        self.wire_slider(&ctx.tx);
        self.wire_thumb_font_buttons(&ctx.tx);
        self.wire_columns_button(ctx);
        self.wire_toggle_button(&ctx.tx);
        self.wire_bar_interactions(&ctx.tx);
    }

    fn wire_thumb_font_buttons(&self, tx: &Tx) {
        for (btn, delta) in
            [(&self.thumb_font_dec, -1i16), (&self.thumb_font_inc, 1i16)]
        {
            let (state, font_box, dec, inc, tx) = (
                self.state.clone(),
                self.thumb_font_box.clone(),
                self.thumb_font_dec.clone(),
                self.thumb_font_inc.clone(),
                tx.clone(),
            );
            btn.connect_clicked(move |_| {
                let current = state.thumb_text_font_size.get();
                let next = step_thumb_text_font_size(current, delta);
                if next == current {
                    return;
                }
                state.thumb_text_font_size.set(next);
                let size = if state.list_view.get() {
                    state.list_size.get()
                } else {
                    state.grid_size.get()
                };
                sync_thumb_font_controls(&font_box, &dec, &inc, size, next);
                tx.emit(Msg::SetThumbTextFontSize(next));
            });
        }
    }

    fn wire_bar_interactions(&self, tx: &Tx) {
        let motion = gtk::EventControllerMotion::new();
        let (st_e, chev_e) = (self.state.clone(), self.chevron.clone());
        motion.connect_enter(move |_, _, _| {
            st_e.bar_hovered.set(true);
            if st_e.collapsed.get() {
                chev_e.queue_draw();
            }
        });
        let (st_l, chev_l) = (self.state.clone(), self.chevron.clone());
        motion.connect_leave(move |_| {
            st_l.bar_hovered.set(false);
            if st_l.collapsed.get() {
                chev_l.queue_draw();
            }
        });
        self.bar.add_controller(motion);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (state, bar, controls, badge, mini, btn, chev, tx) = (
            self.state.clone(),
            self.bar.clone(),
            self.controls.clone(),
            self.size_badge.clone(),
            self.mini_slider.clone(),
            self.toggle_btn.clone(),
            self.chevron.clone(),
            tx.clone(),
        );
        click.connect_released(move |_, _, x, y| {
            if !state.collapsed.get() {
                return;
            }
            let on_toggle =
                bar.pick(x, y, gtk::PickFlags::DEFAULT).is_some_and(|w| {
                    w == *btn.upcast_ref::<gtk::Widget>() || w.is_ancestor(&btn)
                });
            if on_toggle {
                return;
            }
            apply_collapsed(
                &state, &bar, &controls, &badge, &mini, &btn, &chev, false,
            );
            tx.emit(Msg::SetViewMenuCollapsed(false));
        });
        self.bar.add_controller(click);
    }

    fn wire_slider(&self, tx: &Tx) {
        let (state, icon, label, badge, ov, mini, font_box, dec, inc, tx) = (
            self.state.clone(),
            self.size_icon.clone(),
            self.size_label.clone(),
            self.size_badge.clone(),
            self.slider_overlay.clone(),
            self.mini_slider.clone(),
            self.thumb_font_box.clone(),
            self.thumb_font_dec.clone(),
            self.thumb_font_inc.clone(),
            tx.clone(),
        );
        self.slider.connect_value_changed(move |scale| {
            if state.syncing.get() {
                return;
            }
            let idx = scale.value().round().max(0.0) as usize;
            if (scale.value() - idx as f64).abs() > f64::EPSILON {
                state.syncing.set(true);
                scale.set_value(idx as f64);
                state.syncing.set(false);
            }
            let list_view = state.list_view.get();
            if list_view {
                let next = CardSize::from_list_index(idx);
                if next != state.list_size.get() {
                    state.list_size.set(next);
                    sync_size_badge(&icon, &label, &badge, next);
                    sync_thumb_font_controls(
                        &font_box,
                        &dec,
                        &inc,
                        next,
                        state.thumb_text_font_size.get(),
                    );
                    mini.set_margin_end(mini_slider_right_reserve(
                        true,
                        next.is_thumbnail(),
                    ));
                    ov.queue_allocate();
                    mini.queue_draw();
                    tx.emit(Msg::SetListCardSize(next));
                }
            } else {
                let next = CardSize::from_grid_index(idx);
                if next != state.grid_size.get() {
                    state.grid_size.set(next);
                    sync_size_badge(&icon, &label, &badge, next);
                    sync_thumb_font_controls(
                        &font_box,
                        &dec,
                        &inc,
                        next,
                        state.thumb_text_font_size.get(),
                    );
                    mini.set_margin_end(mini_slider_right_reserve(
                        false,
                        next.is_thumbnail(),
                    ));
                    ov.queue_allocate();
                    mini.queue_draw();
                    tx.emit(Msg::SetGridCardSize(next));
                }
            }
        });
    }

    fn wire_columns_button(&self, ctx: &Ctx) {
        let (state, ctx) = (self.state.clone(), ctx.clone());
        self.columns_btn.connect_clicked(move |btn| {
            let panel_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
            panel_box.add_css_class("list-columns-panel");
            panel_box.set_size_request(240, -1);
            let cols = Rc::new(RefCell::new(state.columns.borrow().clone()));
            populate_columns_panel(&panel_box, &cols, &ctx, "");
            ctx.panel.toggle(btn, &panel_box);
        });
    }

    fn wire_toggle_button(&self, tx: &Tx) {
        let (state, bar, controls, badge, mini, btn, chev, tx) = (
            self.state.clone(),
            self.bar.clone(),
            self.controls.clone(),
            self.size_badge.clone(),
            self.mini_slider.clone(),
            self.toggle_btn.clone(),
            self.chevron.clone(),
            tx.clone(),
        );
        self.toggle_btn.connect_clicked(move |_| {
            let next = !state.collapsed.get();
            apply_collapsed(
                &state, &bar, &controls, &badge, &mini, &btn, &chev, next,
            );
            tx.emit(Msg::SetViewMenuCollapsed(next));
        });
    }

    pub fn set_collapsed(&self, collapsed: bool) {
        if self.state.collapsed.get() == collapsed {
            return;
        }
        apply_collapsed(
            &self.state,
            &self.bar,
            &self.controls,
            &self.size_badge,
            &self.mini_slider,
            &self.toggle_btn,
            &self.chevron,
            collapsed,
        );
    }

    pub fn sync(
        &self,
        list_view: bool,
        grid_size: CardSize,
        list_size: CardSize,
        columns: &[String],
        thumb_text_font_size: u16,
    ) {
        let list_clamped = list_size.clamp_for_list();
        let clamped_font = clamp_thumb_text_font_size(thumb_text_font_size);
        let mode_changed = self.state.list_view.get() != list_view;
        let font_changed =
            self.state.thumb_text_font_size.get() != clamped_font;
        let same_cols = *self.state.columns.borrow() == columns;
        if self.state.initialized.get()
            && !mode_changed
            && !font_changed
            && self.state.grid_size.get() == grid_size
            && self.state.list_size.get() == list_clamped
            && same_cols
        {
            return;
        }
        self.state.initialized.set(true);
        self.state.list_view.set(list_view);
        self.state.grid_size.set(grid_size);
        self.state.list_size.set(list_clamped);
        self.state.thumb_text_font_size.set(clamped_font);
        if !same_cols {
            *self.state.columns.borrow_mut() = normalize_list_columns(columns);
        }

        self.view_toggle.set_icon_name(if list_view {
            "view-grid-symbolic"
        } else {
            "view-list-symbolic"
        });
        self.columns_btn.set_visible(list_view);

        let active_size = if list_view { list_clamped } else { grid_size };
        sync_thumb_font_controls(
            &self.thumb_font_box,
            &self.thumb_font_dec,
            &self.thumb_font_inc,
            active_size,
            clamped_font,
        );
        self.mini_slider.set_margin_end(mini_slider_right_reserve(
            list_view,
            active_size.is_thumbnail(),
        ));
        self.state.syncing.set(true);
        if mode_changed {
            configure_slider_marks(&self.slider, list_view);
        }
        self.slider.set_value(active_size.slider_index() as f64);
        self.state.syncing.set(false);
        sync_size_badge(
            &self.size_icon,
            &self.size_label,
            &self.size_badge,
            active_size,
        );
        self.slider_overlay.queue_allocate();
        self.mini_slider.queue_draw();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_collapsed(
    state: &MenuState,
    bar: &gtk::Box,
    controls: &gtk::Box,
    size_badge: &gtk::Box,
    mini_slider: &gtk::DrawingArea,
    toggle_btn: &gtk::Button,
    chevron: &gtk::DrawingArea,
    collapsed: bool,
) {
    state.collapsed.set(collapsed);
    controls.set_visible(!collapsed);
    size_badge.set_visible(!collapsed);
    mini_slider.set_visible(collapsed);
    chevron.set_content_height(if collapsed { 6 } else { 10 });
    chevron.queue_draw();
    mini_slider.queue_draw();
    toggle_btn.set_valign(if collapsed {
        gtk::Align::End
    } else {
        gtk::Align::Center
    });
    toggle_btn.set_tooltip_text(Some(if collapsed {
        "表示メニューを開く"
    } else {
        "表示メニューを閉じる"
    }));
    bar.set_cursor_from_name(collapsed.then_some("pointer"));
    bar.set_tooltip_text(collapsed.then_some("表示メニューを開く"));
    set_class(bar, "items-view-menu-collapsed", collapsed);
}

#[cfg(test)]
mod tests {
    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use super::{
        add_column, badge_anchor_ratio, chevron_is_hovered, compute_badge_x,
        mini_indicator_center_y, mini_indicator_shape,
        mini_slider_right_reserve, mini_tick_height, move_column,
        remove_column, slider_long_mark_index, MiniIndicatorShape, ViewMenu,
    };
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::view_prefs::CardSize;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    #[test]
    fn slider_long_mark_index_points_to_icon_large() {
        assert_eq!(
            slider_long_mark_index(),
            CardSize::IconLarge.slider_index()
        );
        assert_eq!(slider_long_mark_index(), 2);
    }

    #[test]
    fn badge_positioning_and_mini_slider_helpers_follow_view_mode() {
        assert!((badge_anchor_ratio(false) - (4.5 / 8.0)).abs() < 1e-6);
        assert!((badge_anchor_ratio(true) - (3.5 / 6.0)).abs() < 1e-6);
        assert!(compute_badge_x(20, 40, 0.5) == 0);
        let grid_x = compute_badge_x(300, 40, badge_anchor_ratio(false));
        let expected_mid = 10.0 + 280.0 * (4.5 / 8.0);
        assert!((f64::from(grid_x) + 20.0 - expected_mid).abs() <= 1.0);
        assert!(
            mini_slider_right_reserve(true, false)
                > mini_slider_right_reserve(false, false)
        );
        assert!(
            mini_slider_right_reserve(false, true)
                > mini_slider_right_reserve(false, false)
        );
        assert!(
            mini_slider_right_reserve(true, true)
                > mini_slider_right_reserve(true, false)
        );
        assert_eq!(mini_indicator_shape(false), MiniIndicatorShape::Circle);
        assert_eq!(
            mini_indicator_shape(true),
            MiniIndicatorShape::DownTriangle
        );
        assert!((mini_tick_height(false) - 2.5).abs() < 1e-6);
        assert!((mini_tick_height(true) - 4.0).abs() < 1e-6);
        assert!(
            mini_indicator_center_y() + 1.9 <= 7.0 - mini_tick_height(false)
        );
    }

    #[test]
    fn view_menu_starts_expanded_and_toggles_collapsed_state_with_msg() {
        use std::cell::RefCell;
        use std::rc::Rc;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let seen_c = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    seen_c.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let menu = ViewMenu::new(&ctx);

            assert!(menu.controls.is_visible());
            assert!(menu.size_badge.is_visible());
            assert!(!menu.size_badge.can_target());
            assert!(!menu.mini_slider.is_visible());
            assert!(!menu.mini_slider.can_target());
            assert_eq!(menu.mini_slider.content_height(), 7);
            assert!(!menu.bar.has_css_class("items-view-menu-collapsed"));
            assert!(menu.toggle_btn.has_css_class("items-view-menu-toggle"));
            assert_eq!(
                menu.size_icon.icon_name().as_deref(),
                Some("user-home-symbolic")
            );
            assert_eq!(menu.size_label.label(), "大");
            let first_ctrl = menu.controls.first_child().unwrap();
            let last_ctrl = menu.controls.last_child().unwrap();
            assert_eq!(first_ctrl.widget_name(), "items-size-slider-overlay");
            assert_eq!(last_ctrl.widget_name(), "items-view-toggle");
            let open_chevron = menu
                .toggle_btn
                .child()
                .and_downcast::<gtk::DrawingArea>()
                .expect("open toggle must use DrawingArea chevron");
            assert_eq!(open_chevron.widget_name(), "items-view-menu-chevron");
            assert_eq!(open_chevron.content_width(), 32);
            assert_eq!(open_chevron.content_height(), 10);

            menu.toggle_btn.emit_clicked();
            assert!(!menu.controls.is_visible());
            assert!(!menu.size_badge.is_visible());
            assert!(menu.mini_slider.is_visible());
            assert!(menu.bar.has_css_class("items-view-menu-collapsed"));
            let chevron = menu
                .toggle_btn
                .child()
                .and_downcast::<gtk::DrawingArea>()
                .expect("collapsed toggle must keep DrawingArea chevron");
            assert_eq!(chevron, open_chevron);
            assert_eq!(chevron.content_width(), 32);
            assert_eq!(chevron.content_height(), 6);
            let ctx_main = glib::MainContext::default();
            while ctx_main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [Msg::SetViewMenuCollapsed(true)]
            ));

            menu.toggle_btn.emit_clicked();
            assert!(menu.controls.is_visible());
            assert!(menu.size_badge.is_visible());
            assert!(!menu.mini_slider.is_visible());
            assert!(!menu.bar.has_css_class("items-view-menu-collapsed"));
            assert_eq!(chevron.content_width(), 32);
            assert_eq!(chevron.content_height(), 10);
            while ctx_main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [Msg::SetViewMenuCollapsed(false)]
            ));

            menu.set_collapsed(true);
            assert!(!menu.controls.is_visible());
            assert!(!menu.size_badge.is_visible());
            while ctx_main.iteration(false) {}
            assert!(seen.take().is_empty());
        });
    }

    #[test]
    fn column_order_helpers_keep_name_first_and_mutate_others() {
        let cols = vec![
            "name".into(),
            "size".into(),
            "status".into(),
            "mtime".into(),
        ];
        assert_eq!(move_column(&cols, 0, 1), cols);
        assert_eq!(move_column(&cols, 1, -1), cols);
        assert_eq!(
            move_column(&cols, 2, -1),
            vec!["name", "status", "size", "mtime"]
        );
        assert_eq!(
            remove_column(&cols, "status"),
            vec!["name", "size", "mtime"]
        );
        assert_eq!(remove_column(&cols, "name"), cols);
        assert_eq!(
            add_column(&cols, "project"),
            vec!["name", "size", "status", "mtime", "project"]
        );
    }

    #[test]
    fn chevron_hover_tracks_whole_bar_only_when_collapsed() {
        assert!(!chevron_is_hovered(false, false, false));
        assert!(!chevron_is_hovered(false, false, true));
        assert!(chevron_is_hovered(false, true, false));
        assert!(chevron_is_hovered(true, false, true));
        assert!(chevron_is_hovered(true, true, false));
        assert!(!chevron_is_hovered(true, false, false));
    }

    #[test]
    fn thumb_font_controls_show_on_thumbnail_sizes_and_emit_steps() {
        use std::cell::RefCell;
        use std::rc::Rc;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let seen_c = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    seen_c.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let menu = ViewMenu::new(&ctx);

            assert!(!menu.thumb_font_box.is_visible());
            menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 12);
            assert!(menu.thumb_font_box.is_visible());
            assert!(menu.thumb_font_dec.is_sensitive());
            assert!(menu.thumb_font_inc.is_sensitive());

            menu.thumb_font_inc.emit_clicked();
            menu.thumb_font_dec.emit_clicked();
            menu.thumb_font_dec.emit_clicked();
            let main = glib::MainContext::default();
            while main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [
                    Msg::SetThumbTextFontSize(13),
                    Msg::SetThumbTextFontSize(12),
                    Msg::SetThumbTextFontSize(11),
                ]
            ));

            menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 6);
            assert!(!menu.thumb_font_dec.is_sensitive());
            assert!(menu.thumb_font_inc.is_sensitive());

            menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 24);
            assert!(menu.thumb_font_dec.is_sensitive());
            assert!(!menu.thumb_font_inc.is_sensitive());

            menu.sync(true, CardSize::Thumb4, CardSize::IconLarge, &[], 12);
            assert!(!menu.thumb_font_box.is_visible());
            menu.sync(true, CardSize::Thumb4, CardSize::Thumb3, &[], 12);
            assert!(menu.thumb_font_box.is_visible());
        });
    }
}
