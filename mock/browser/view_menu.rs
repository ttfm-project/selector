mod drawing;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

#[cfg(test)]
pub(super) use self::drawing::{
    badge_anchor_ratio, chevron_is_hovered, compute_badge_x,
    mini_indicator_center_y, mini_indicator_shape, mini_slider_right_reserve,
    mini_tick_height, slider_long_mark_index, MiniIndicatorShape,
};
#[cfg(not(test))]
use self::drawing::{
    badge_anchor_ratio, compute_badge_x, mini_slider_right_reserve,
};
use self::drawing::{build_chevron_widget, build_mini_slider_widget};
use super::prefs::{
    clamp_thumb_text_font_size, normalize_list_columns,
    step_thumb_text_font_size, CardSize, DEFAULT_LIST_COLUMNS,
    THUMB_TEXT_FONT_SIZE_DEFAULT, THUMB_TEXT_FONT_SIZE_MAX,
    THUMB_TEXT_FONT_SIZE_MIN,
};
use crate::app::Msg;
use crate::kit::{on_click, set_class, Tx, UiShell};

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

pub(in crate::browser) struct ViewMenu {
    pub bar: gtk::Box,
    #[cfg(test)]
    pub(super) controls: gtk::Box,
    #[cfg(not(test))]
    controls: gtk::Box,
    view_toggle: gtk::Button,
    slider_overlay: gtk::Overlay,
    slider: gtk::Scale,
    #[cfg(test)]
    pub(super) size_badge: gtk::Box,
    #[cfg(not(test))]
    size_badge: gtk::Box,
    #[cfg(test)]
    pub(super) size_icon: gtk::Image,
    #[cfg(not(test))]
    size_icon: gtk::Image,
    #[cfg(test)]
    pub(super) size_label: gtk::Label,
    #[cfg(not(test))]
    size_label: gtk::Label,
    #[cfg(test)]
    pub(super) mini_slider: gtk::DrawingArea,
    #[cfg(not(test))]
    mini_slider: gtk::DrawingArea,
    #[cfg(test)]
    pub(super) thumb_font_box: gtk::Box,
    #[cfg(not(test))]
    thumb_font_box: gtk::Box,
    #[cfg(test)]
    pub(super) thumb_font_dec: gtk::Button,
    #[cfg(not(test))]
    thumb_font_dec: gtk::Button,
    #[cfg(test)]
    pub(super) thumb_font_inc: gtk::Button,
    #[cfg(not(test))]
    thumb_font_inc: gtk::Button,
    #[cfg(test)]
    pub(super) toggle_btn: gtk::Button,
    #[cfg(not(test))]
    toggle_btn: gtk::Button,
    chevron: gtk::DrawingArea,
    state: Rc<MenuState>,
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

impl ViewMenu {
    pub fn new(shell: &UiShell) -> Self {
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
        on_click(&view_toggle, &shell.tx, Msg::ToggleView);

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
            toggle_btn,
            chevron,
            state,
        };
        menu.wire_controls(shell);
        menu
    }

    fn wire_controls(&self, shell: &UiShell) {
        self.wire_slider(&shell.tx);
        self.wire_thumb_font_buttons(&shell.tx);
        self.wire_toggle_button(&shell.tx);
        self.wire_bar_interactions(&shell.tx);
    }

    fn wire_thumb_font_buttons(&self, tx: &Tx) {
        for (btn, delta) in
            [(&self.thumb_font_dec, -1i16), (&self.thumb_font_inc, 1i16)]
        {
            let (state, font_box, dec, inc, tx) = (
                self.state.clone(),
                self.thumb_font_box.downgrade(),
                self.thumb_font_dec.downgrade(),
                self.thumb_font_inc.downgrade(),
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
                if let (Some(font_box), Some(dec), Some(inc)) =
                    (font_box.upgrade(), dec.upgrade(), inc.upgrade())
                {
                    sync_thumb_font_controls(&font_box, &dec, &inc, size, next);
                }
                tx.emit(Msg::SetThumbTextFontSize(next));
            });
        }
    }

    fn wire_bar_interactions(&self, tx: &Tx) {
        let motion = gtk::EventControllerMotion::new();
        let (st_e, chev_e) = (self.state.clone(), self.chevron.downgrade());
        motion.connect_enter(move |_, _, _| {
            st_e.bar_hovered.set(true);
            if st_e.collapsed.get() {
                if let Some(chev_e) = chev_e.upgrade() {
                    chev_e.queue_draw();
                }
            }
        });
        let (st_l, chev_l) = (self.state.clone(), self.chevron.downgrade());
        motion.connect_leave(move |_| {
            st_l.bar_hovered.set(false);
            if st_l.collapsed.get() {
                if let Some(chev_l) = chev_l.upgrade() {
                    chev_l.queue_draw();
                }
            }
        });
        self.bar.add_controller(motion);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (state, bar, controls, badge, mini, btn, chev, tx) = (
            self.state.clone(),
            self.bar.downgrade(),
            self.controls.downgrade(),
            self.size_badge.downgrade(),
            self.mini_slider.downgrade(),
            self.toggle_btn.downgrade(),
            self.chevron.downgrade(),
            tx.clone(),
        );
        click.connect_released(move |_, _, x, y| {
            if !state.collapsed.get() {
                return;
            }
            let (
                Some(bar),
                Some(controls),
                Some(badge),
                Some(mini),
                Some(btn),
                Some(chev),
            ) = (
                bar.upgrade(),
                controls.upgrade(),
                badge.upgrade(),
                mini.upgrade(),
                btn.upgrade(),
                chev.upgrade(),
            )
            else {
                return;
            };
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
            self.size_icon.downgrade(),
            self.size_label.downgrade(),
            self.size_badge.downgrade(),
            self.slider_overlay.downgrade(),
            self.mini_slider.downgrade(),
            self.thumb_font_box.downgrade(),
            self.thumb_font_dec.downgrade(),
            self.thumb_font_inc.downgrade(),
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
            let (
                Some(icon),
                Some(label),
                Some(badge),
                Some(ov),
                Some(mini),
                Some(font_box),
                Some(dec),
                Some(inc),
            ) = (
                icon.upgrade(),
                label.upgrade(),
                badge.upgrade(),
                ov.upgrade(),
                mini.upgrade(),
                font_box.upgrade(),
                dec.upgrade(),
                inc.upgrade(),
            )
            else {
                return;
            };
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
                        next.is_thumbnail(),
                    ));
                    ov.queue_allocate();
                    mini.queue_draw();
                    tx.emit(Msg::SetGridCardSize(next));
                }
            }
        });
    }

    fn wire_toggle_button(&self, tx: &Tx) {
        let (state, bar, controls, badge, mini, btn, chev, tx) = (
            self.state.clone(),
            self.bar.downgrade(),
            self.controls.downgrade(),
            self.size_badge.downgrade(),
            self.mini_slider.downgrade(),
            self.toggle_btn.downgrade(),
            self.chevron.downgrade(),
            tx.clone(),
        );
        self.toggle_btn.connect_clicked(move |_| {
            let (
                Some(bar),
                Some(controls),
                Some(badge),
                Some(mini),
                Some(btn),
                Some(chev),
            ) = (
                bar.upgrade(),
                controls.upgrade(),
                badge.upgrade(),
                mini.upgrade(),
                btn.upgrade(),
                chev.upgrade(),
            )
            else {
                return;
            };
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

        let active_size = if list_view { list_clamped } else { grid_size };
        sync_thumb_font_controls(
            &self.thumb_font_box,
            &self.thumb_font_dec,
            &self.thumb_font_inc,
            active_size,
            clamped_font,
        );
        self.mini_slider.set_margin_end(mini_slider_right_reserve(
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
