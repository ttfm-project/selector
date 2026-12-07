use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::{Item, ItemKind, TagType};

use super::super::dnd::{self, Zone};
use super::super::preview::{
    build_close_button, build_mode_switcher, build_nav_pos_label,
    build_preview_body, BuiltPreview, PreparedImageViewer,
};
use super::super::{
    ancestor, button, clear, scrolled, set_class, stack_icon_widget, Tx,
};
use super::Items;
use crate::app::Msg;
use crate::model::preview::{
    clamp_text_font_size, focus_wheel_step, load_preview, FocusNav,
    FocusPreviewMode, PreviewContent, PreviewKind,
};
use crate::model::tags::{
    display_name, focus_actions_for, focus_type_for_definition, icon_name,
    item_path, item_title, meta_wildcard_hint, parse_tag_title,
    type_property_badges, FocusAction,
};
use crate::model::ui_prefs::{focus_preview_enabled_in, focus_preview_mode_in};

pub(super) type FocusRenderState = (
    Vec<Item>,
    Option<bool>,
    Vec<String>,
    bool,
    BTreeMap<String, FocusPreviewMode>,
    BTreeMap<String, bool>,
    Option<FocusNav>,
);

struct PreviewFocusSpec<'a> {
    focused: &'a [Item],
    title: String,
    kind: PreviewKind,
    mode: FocusPreviewMode,
    nav: Option<FocusNav>,
    built: BuiltPreview,
    stage_pin: Option<bool>,
    preview: bool,
}

struct IconFocusSpec<'a> {
    focused: &'a [Item],
    first: &'a Item,
    title: String,
    prop_badges: &'a [String],
    nav: Option<FocusNav>,
    stage_pin: Option<bool>,
    preview: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardLayout {
    Compact,
    FixedMedium,
    Large,
    Viewer,
}

fn is_on_focus_backdrop(gesture: &gtk::GestureClick, x: f64, y: f64) -> bool {
    let picked = gesture
        .widget()
        .and_then(|dimmer| dimmer.pick(x, y, gtk::PickFlags::DEFAULT));
    let on_fg = |w: &gtk::Widget| {
        w.has_css_class("focus-card") || w.has_css_class("focus-nav-side")
    };
    picked.is_some_and(|picked| ancestor(&picked, on_fg).is_none())
}

fn side_nav_button(
    label: &str,
    name: &str,
    tip: &str,
    msg: Msg,
    align: gtk::Align,
    tx: &Tx,
) -> gtk::Button {
    let btn = button(label, tx, msg);
    btn.set_widget_name(name);
    btn.add_css_class("focus-nav-side");
    btn.set_tooltip_text(Some(tip));
    btn.set_halign(align);
    btn.set_valign(gtk::Align::Fill);
    btn.set_margin_top(64);
    btn.set_margin_bottom(64);
    btn.set_margin_start(0);
    btn.set_margin_end(0);
    btn.set_visible(false);
    btn
}

pub(super) fn focus_layer(
    overlay: &gtk::Overlay,
    tx: &Tx,
    focus_nav: &Rc<Cell<Option<FocusNav>>>,
) -> (gtk::Overlay, gtk::Box, gtk::Button, gtk::Button) {
    let dimmer = gtk::Overlay::new();
    dimmer.add_css_class("focus-dimmer");
    dimmer.set_visible(false);
    let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    host.set_hexpand(true);
    host.set_vexpand(true);
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("focus-card");
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);
    card.set_vexpand(true);
    card.set_size_request(400, -1);
    let card_scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    card_scroll.connect_scroll(|_, _, _| glib::Propagation::Stop);
    card.add_controller(card_scroll);
    host.append(&card);
    dimmer.set_child(Some(&host));

    let nav_prev = side_nav_button(
        "◀",
        "focus-nav-prev",
        "前のアイテム (←)",
        Msg::StepFocus(-1),
        gtk::Align::Start,
        tx,
    );
    let nav_next = side_nav_button(
        "▶",
        "focus-nav-next",
        "次のアイテム (→)",
        Msg::StepFocus(1),
        gtk::Align::End,
        tx,
    );
    dimmer.add_overlay(&nav_prev);
    dimmer.add_overlay(&nav_next);

    let dimmer_scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    let (nav_scroll, tx_scroll) = (focus_nav.clone(), tx.clone());
    dimmer_scroll.connect_scroll(move |_, _, dy| {
        if nav_scroll.get().is_some() {
            if let Some(delta) = focus_wheel_step(dy) {
                tx_scroll.emit(Msg::StepFocus(delta));
            }
        }
        glib::Propagation::Stop
    });
    dimmer.add_controller(dimmer_scroll);

    dnd::drop_target(&dimmer, tx, || Zone::Center);
    let pressed_backdrop = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    let pressed_on_press = pressed_backdrop.clone();
    click.connect_pressed(move |gesture, _, x, y| {
        let on_backdrop = is_on_focus_backdrop(gesture, x, y);
        pressed_on_press.set(on_backdrop);
        if on_backdrop {
            // Defer closing until release so `dimmer` is never hidden mid-press
            // while pointer/D&D capture or active state tracking is in flight.
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    let tx = tx.clone();
    click.connect_released(move |gesture, _, x, y| {
        if pressed_backdrop.take() && is_on_focus_backdrop(gesture, x, y) {
            tx.emit(Msg::ClickBackground);
        }
    });
    dimmer.add_controller(click);
    overlay.add_overlay(&dimmer);
    (dimmer, card, nav_prev, nav_next)
}

fn member_focus_msg(item: &Item) -> Option<Msg> {
    if item.item_kind == ItemKind::Tag {
        return parse_tag_title(&item_title(item)).map(Msg::FocusTag);
    }
    if item.item_kind == ItemKind::Type {
        return Some(Msg::FocusType(TagType::from(item_title(item))));
    }
    item.id.is_stored().then(|| Msg::FocusItems(vec![item.id]))
}

impl Items {
    pub fn set_focus_preview_modes(
        &self,
        modes: &BTreeMap<String, FocusPreviewMode>,
    ) {
        *self.preview_modes.borrow_mut() = modes.clone();
    }

    pub fn set_focus_preview_enabled(&self, enabled: &BTreeMap<String, bool>) {
        *self.preview_enabled.borrow_mut() = enabled.clone();
    }

    pub fn set_focus_nav(&self, nav: Option<FocusNav>) {
        self.focus_nav.set(nav);
    }

    pub fn set_focus_text_font_size(&self, size: u16) {
        self.text_font_size.set(clamp_text_font_size(size));
    }

    fn mode_for(&self, kind: PreviewKind) -> FocusPreviewMode {
        focus_preview_mode_in(&self.preview_modes.borrow(), kind)
    }

    fn is_enabled_for(&self, kind: PreviewKind) -> bool {
        focus_preview_enabled_in(&self.preview_enabled.borrow(), kind)
    }

    fn sync_side_nav(&self, has_focus: bool, nav: Option<FocusNav>) {
        for btn in [&self.nav_prev, &self.nav_next] {
            btn.remove_css_class("focus-hud-hidden");
            btn.set_can_target(true);
        }
        let Some(nav) = nav.filter(|_| has_focus) else {
            self.nav_prev.set_visible(false);
            self.nav_next.set_visible(false);
            return;
        };
        self.nav_prev.set_visible(true);
        self.nav_next.set_visible(true);
        self.nav_prev.set_sensitive(nav.has_prev());
        self.nav_next.set_sensitive(nav.has_next());
    }

    fn apply_card_layout(&self, layout: CardLayout) {
        set_class(
            &self.card,
            "focus-card-medium",
            layout == CardLayout::FixedMedium,
        );
        set_class(
            &self.card,
            "focus-card-large",
            matches!(layout, CardLayout::Large | CardLayout::Viewer),
        );
        set_class(
            &self.card,
            "focus-card-viewer",
            layout == CardLayout::Viewer,
        );
        match layout {
            CardLayout::Compact => {
                self.card.set_halign(gtk::Align::Center);
                self.card.set_valign(gtk::Align::Center);
                self.card.set_hexpand(false);
                self.card.set_vexpand(true);
                self.card.set_size_request(400, -1);
            }
            CardLayout::FixedMedium => {
                self.card.set_halign(gtk::Align::Center);
                self.card.set_valign(gtk::Align::Center);
                self.card.set_hexpand(false);
                self.card.set_vexpand(true);
                self.card.set_size_request(560, 440);
            }
            CardLayout::Large | CardLayout::Viewer => {
                self.card.set_halign(gtk::Align::Fill);
                self.card.set_valign(gtk::Align::Fill);
                self.card.set_hexpand(true);
                self.card.set_vexpand(true);
                self.card.set_size_request(-1, -1);
            }
        }
    }

    fn build_actions_row(
        &self,
        focused: &[Item],
        stage_pin: Option<bool>,
        preview: bool,
    ) -> gtk::Box {
        let tx = &self.shared.ctx.tx;
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        actions.set_halign(gtk::Align::Center);
        for action in focus_actions_for(focused) {
            if preview && !matches!(action, FocusAction::OpenExternal) {
                continue;
            }
            let btn = match action {
                FocusAction::QueryReplace(q) => {
                    let b = button("↑ 検索", tx, Msg::SetQuery(q));
                    b.add_css_class("suggested-action");
                    b.set_tooltip_text(Some("この条件でクエリを上書き"));
                    b
                }
                FocusAction::QueryAppend(q) => {
                    let b =
                        button("& 追加", tx, Msg::AppendQuery("&".into(), q));
                    b.set_tooltip_text(Some("この条件を & でクエリへ追加"));
                    b
                }
                FocusAction::ShowAsItem(q) => {
                    let b = button("アイテムとして表示", tx, Msg::SetQuery(q));
                    b.set_tooltip_text(Some("定義アイテム自身を一覧へ表示"));
                    b
                }
                FocusAction::OpenExternal => {
                    let b = button("開く (Enter)", tx, Msg::OpenFocused);
                    b.add_css_class("suggested-action");
                    b
                }
                FocusAction::Delete => {
                    let b = button("削除", tx, Msg::DeleteFocused);
                    b.add_css_class("destructive-action");
                    b
                }
            };
            actions.append(&btn);
        }
        if let Some(pinned) = stage_pin.filter(|_| !preview) {
            let (label, tip) = if pinned {
                ("仮置き解除", "一時配置へ戻す")
            } else {
                ("仮置きへ固定", "下ペインの仮置きへ固定")
            };
            let pin = button(label, tx, Msg::ToggleFocusedStagePin);
            pin.set_widget_name("focus-stage-pin");
            pin.set_tooltip_text(Some(tip));
            actions.append(&pin);
        }
        actions.append(&button("閉じる (Esc)", tx, Msg::ClickBackground));
        actions
    }

    fn make_viewer_top_bar(
        &self,
        focused: &[Item],
        title: String,
        toolbar: Option<&gtk::Box>,
        nav: Option<FocusNav>,
        kind: PreviewKind,
        mode: FocusPreviewMode,
    ) -> gtk::Box {
        let tx = &self.shared.ctx.tx;
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_widget_name("focus-viewer-bar");
        top.add_css_class("focus-viewer-bar");
        let label = gtk::Label::new(Some(&title));
        label.add_css_class("title-4");
        label.set_hexpand(true);
        label.set_halign(gtk::Align::Start);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        let paths: Vec<_> = focused.iter().filter_map(item_path).collect();
        dnd::drag_source(&label, move |_| {
            (!paths.is_empty()).then(|| (title.clone(), dnd::files(&paths)))
        });
        top.append(&label);
        if let Some(toolbar) = toolbar {
            top.append(toolbar);
        }
        if let Some(nav) = nav {
            top.append(&build_nav_pos_label(nav));
        }
        top.append(&build_mode_switcher(kind, mode, tx));
        top.append(&build_close_button(tx));
        top
    }

    fn fill_image_viewer(
        &self,
        focused: &[Item],
        title: String,
        nav: Option<FocusNav>,
        viewer: PreparedImageViewer,
        stage_pin: Option<bool>,
        preview: bool,
    ) {
        self.apply_card_layout(CardLayout::Viewer);
        let toolbar = viewer.toolbar().clone();
        let top = self.make_viewer_top_bar(
            focused,
            title,
            Some(&toolbar),
            nav,
            PreviewKind::Image,
            FocusPreviewMode::Large,
        );
        top.add_css_class("focus-hud-bar");

        let actions_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        actions_bar.set_widget_name("focus-hud-actions");
        actions_bar.add_css_class("focus-hud-bar");
        actions_bar
            .append(&self.build_actions_row(focused, stage_pin, preview));

        let nav_tx = nav.is_some().then(|| self.shared.ctx.tx.clone());
        let overlay = viewer.build_overlay(
            &top,
            &actions_bar,
            &[&self.nav_prev, &self.nav_next],
            nav_tx,
        );
        self.card.append(&overlay);
    }

    fn fill_preview_focus(&self, spec: PreviewFocusSpec<'_>) {
        let layout = if spec.mode == FocusPreviewMode::Large {
            CardLayout::Large
        } else {
            CardLayout::FixedMedium
        };
        self.apply_card_layout(layout);
        let top = self.make_viewer_top_bar(
            spec.focused,
            spec.title,
            spec.built.toolbar.as_ref(),
            spec.nav,
            spec.kind,
            spec.mode,
        );
        self.card.append(&top);
        self.card.append(&spec.built.body);
        self.card.append(&self.build_actions_row(
            spec.focused,
            spec.stage_pin,
            spec.preview,
        ));
    }

    fn fill_icon_focus(&self, spec: IconFocusSpec<'_>) {
        let tx = &self.shared.ctx.tx;
        self.apply_card_layout(CardLayout::Compact);

        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_halign(gtk::Align::End);
        if let Some(nav) = spec.nav {
            top.append(&build_nav_pos_label(nav));
        }
        top.append(&build_close_button(tx));
        self.card.append(&top);

        let is_stack = spec.focused.len() > 1;
        let header = gtk::Box::new(gtk::Orientation::Vertical, 6);
        if is_stack {
            let icon = stack_icon_widget(48);
            icon.set_halign(gtk::Align::Center);
            icon.set_widget_name("focus-stack-icon");
            header.append(&icon);
        } else {
            let icon = gtk::Image::from_icon_name(icon_name(spec.first));
            icon.set_pixel_size(48);
            icon.set_widget_name("focus-fallback-icon");
            header.append(&icon);
        }
        let label = gtk::Label::new(Some(&spec.title));
        label.add_css_class("title-2");
        header.append(&label);
        let title = spec.title;
        let paths: Vec<_> = spec.focused.iter().filter_map(item_path).collect();
        dnd::drag_source(&header, move |_| {
            (!paths.is_empty()).then(|| (title.clone(), dnd::files(&paths)))
        });
        self.card.append(&header);
        if !spec.prop_badges.is_empty() {
            let props = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            props.set_widget_name("focus-type-props");
            props.add_css_class("focus-props");
            props.set_halign(gtk::Align::Center);
            for badge_text in spec.prop_badges {
                let badge = gtk::Label::new(Some(badge_text));
                badge.add_css_class("focus-prop-badge");
                props.append(&badge);
            }
            self.card.append(&props);
        }
        if spec.focused.len() == 1 {
            if let Some(hint) = meta_wildcard_hint(spec.first) {
                let lbl = gtk::Label::new(Some(hint));
                lbl.set_widget_name("focus-meta-hint");
                lbl.add_css_class("dim-label");
                lbl.set_halign(gtk::Align::Center);
                self.card.append(&lbl);
            }
        }
        if is_stack {
            let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
            for item in spec.focused {
                if let Some(msg) = member_focus_msg(item) {
                    let member = button(&display_name(item), tx, msg);
                    member.add_css_class("flat");
                    member.set_halign(gtk::Align::Start);
                    list.append(&member);
                }
            }
            let scroller = scrolled(&list, false);
            scroller.set_max_content_height(280);
            scroller.set_propagate_natural_height(true);
            self.card.append(&scroller);
        }
        self.card.append(&self.build_actions_row(
            spec.focused,
            spec.stage_pin,
            spec.preview,
        ));
    }

    pub(super) fn show_focus(&self, focused: &[Item], stage_pin: Option<bool>) {
        let preview = self.preview_bar.is_visible();
        let prop_badges = match focused {
            [only] => focus_type_for_definition(only)
                .map(|tag_type| {
                    type_property_badges(
                        &self.shared.ctx.db.type_properties(&tag_type),
                    )
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let modes_map = self.preview_modes.borrow().clone();
        let enabled_map = self.preview_enabled.borrow().clone();
        let nav = self.focus_nav.get();
        let state = (
            focused.to_vec(),
            stage_pin,
            prop_badges.clone(),
            preview,
            modes_map,
            enabled_map,
            nav,
        );
        if *self.focused.borrow() == state {
            return;
        }
        self.focused.replace(state);
        let has_focus = !focused.is_empty();
        set_class(&self.stack, "dimmed-bg", has_focus);
        self.stack.set_can_target(!has_focus);
        self.dimmer.set_visible(has_focus);
        clear(&self.card);
        let Some(first) = focused.first() else {
            self.sync_side_nav(false, None);
            return;
        };
        self.sync_side_nav(true, nav);
        let title = match focused {
            [one] => display_name(one),
            many if many.iter().all(|i| i.item_kind == ItemKind::Tag) => {
                format!("タグスタック ({} 件)", many.len())
            }
            many if many.iter().all(|i| i.item_kind == ItemKind::Type) => {
                format!("Type スタック ({} 件)", many.len())
            }
            many => format!("アイテムスタック ({} 件)", many.len()),
        };
        let content = if focused.len() == 1 {
            load_preview(first)
        } else {
            PreviewContent::None
        };
        let kind = content.kind().filter(|k| self.is_enabled_for(*k));
        let mode = kind.map(|k| self.mode_for(k)).unwrap_or_default();
        if let (
            Some(_),
            PreviewContent::Image { path },
            FocusPreviewMode::Large,
        ) = (kind, &content, mode)
        {
            if let Some(viewer) = PreparedImageViewer::prepare(path) {
                return self.fill_image_viewer(
                    focused, title, nav, viewer, stage_pin, preview,
                );
            }
        }
        let image_drag =
            (focused.len() == 1).then(|| (first.id, title.clone()));
        let built = kind.and_then(|_| {
            build_preview_body(
                &content,
                mode,
                image_drag,
                &self.text_font_size,
                &self.shared.ctx.tx,
            )
        });
        match (kind, built) {
            (Some(kind), Some(built)) => {
                self.fill_preview_focus(PreviewFocusSpec {
                    focused,
                    title,
                    kind,
                    mode,
                    nav,
                    built,
                    stage_pin,
                    preview,
                });
            }
            _ => {
                self.fill_icon_focus(IconFocusSpec {
                    focused,
                    first,
                    title,
                    prop_badges: &prop_badges,
                    nav,
                    stage_pin,
                    preview,
                });
            }
        }
    }
}
