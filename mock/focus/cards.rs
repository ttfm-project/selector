use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::{Item, TagType};

use super::focus_top_bar_left_margin;
use super::model::{
    focus_actions_avail_width, focus_medium_card_size,
    focus_top_bar_visibility, format_item_id_copy_text, format_item_id_tooltip,
};
use super::preview::{Editability, FocusNav, FocusPreviewMode};
use super::title::build_focus_title_widget;
use super::widgets::{
    build_close_button, build_mode_switcher, build_nav_pos_label, BuiltPreview,
    PreparedImageViewer,
};
use super::FocusOverlay;
use crate::app::Msg;
use crate::domain::tags::{
    definition_key, effective_def_kind, icon_name, item_path, item_title,
    meta_wildcard_hint, parse_tag_title, DefItemKind,
};
use crate::kit::dnd;
use crate::kit::identicon::{
    always_icon_tag_widget_for_text, item_id_badge_content,
};
use crate::kit::{button, clear, scrolled, set_class, stack_icon_widget};

pub(super) struct PreviewFocusSpec<'a> {
    pub(super) focused: &'a [Item],
    pub(super) title: String,
    pub(super) mode: FocusPreviewMode,
    pub(super) nav: Option<FocusNav>,
    pub(super) built: BuiltPreview,
    pub(super) stage_pin: Option<bool>,
    pub(super) preview: bool,
    pub(super) has_tab: bool,
    pub(super) edit_state: Option<gtk::Widget>,
    pub(super) editing: bool,
    pub(super) editability: &'a Editability,
}

pub(super) struct IconFocusSpec<'a> {
    pub(super) focused: &'a [Item],
    pub(super) first: &'a Item,
    pub(super) title: String,
    pub(super) prop_badges: &'a [String],
    pub(super) nav: Option<FocusNav>,
    pub(super) stage_pin: Option<bool>,
    pub(super) preview: bool,
    pub(super) edit_state: Option<gtk::Widget>,
    pub(super) editability: &'a Editability,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::focus) enum CardLayout {
    Compact,
    FixedMedium,
    Large,
    Viewer,
}

fn member_focus_msg(item: &Item) -> Option<Msg> {
    match effective_def_kind(item) {
        Some(DefItemKind::Tag) => {
            parse_tag_title(&definition_key(item)).map(Msg::FocusTag)
        }
        Some(DefItemKind::Type) => {
            Some(Msg::FocusType(TagType::from(definition_key(item))))
        }
        None => item.id.is_stored().then(|| Msg::FocusItems(vec![item.id])),
    }
}

impl FocusOverlay {
    pub(super) fn sync_side_nav(&self, has_focus: bool, nav: Option<FocusNav>) {
        for btn in [&self.nav_prev, &self.nav_next] {
            btn.remove_css_class("focus-hud-hidden");
            btn.set_can_target(true);
        }
        let Some(nav) = nav.filter(|_| has_focus) else {
            self.nav_prev.set_visible(false);
            self.nav_next.set_visible(false);
            self.dimmer.queue_allocate();
            return;
        };
        self.nav_prev.set_visible(true);
        self.nav_next.set_visible(true);
        self.nav_prev.set_sensitive(nav.has_prev());
        self.nav_next.set_sensitive(nav.has_next());
        self.dimmer.queue_allocate();
    }

    fn apply_card_layout(&self, layout: CardLayout) {
        self.card_layout.set(layout);
        set_class(
            &self.focus_shell,
            "focus-card-shell-large",
            layout == CardLayout::Large,
        );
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
        let show_drawer =
            matches!(layout, CardLayout::FixedMedium | CardLayout::Compact);
        self.tag_area.root.set_visible(show_drawer);
        set_class(&self.nav_prev, "focus-nav-side-compact", show_drawer);
        set_class(&self.nav_next, "focus-nav-side-compact", show_drawer);
        set_class(
            &self.card,
            "focus-card-with-drawer",
            layout == CardLayout::FixedMedium,
        );
        set_class(
            &self.card,
            "focus-card-compact-with-drawer",
            layout == CardLayout::Compact,
        );
        self.focus_shell.set_halign(gtk::Align::Fill);
        self.focus_shell.set_valign(gtk::Align::Fill);
        self.focus_shell.set_hexpand(true);
        self.focus_shell.set_vexpand(true);
        self.card.set_halign(gtk::Align::Fill);
        self.card.set_valign(gtk::Align::Fill);
        self.card.set_hexpand(true);
        self.card.set_vexpand(true);
        if !show_drawer {
            self.card.set_size_request(-1, -1);
        }
        self.dimmer.queue_allocate();
    }

    fn build_viewer_id_badge(&self, focused: &[Item]) -> Option<gtk::Box> {
        let first = focused.first()?;
        let target = focused.iter().find(|i| i.id.is_stored()).unwrap_or(first);
        let stacked = focused.len() > 1;
        let content = item_id_badge_content(target, stacked, 15);
        let copy_text = format_item_id_copy_text(focused);
        let has_copy = copy_text.is_some();
        let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        badge.set_widget_name("focus-viewer-id");
        badge.add_css_class("focus-viewer-id");
        set_class(&badge, "focus-viewer-id-volatile", !has_copy);
        badge.set_valign(gtk::Align::Center);
        badge.set_tooltip_text(format_item_id_tooltip(focused).as_deref());
        badge.append(&content);
        if let Some(copy_text) = copy_text {
            let tx = self.shell.tx.clone();
            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_PRIMARY);
            click.connect_pressed(|gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
            });
            click.connect_released(move |_, _, _, _| {
                tx.emit(Msg::CopyText(copy_text.clone()));
            });
            badge.add_controller(click);
        }
        Some(badge)
    }

    pub(super) fn sync_focus_id_tab(
        &self,
        focused: &[Item],
        show: bool,
    ) -> bool {
        clear(&self.focus_id_tab);
        *self.focus_id_copy.borrow_mut() = None;
        let Some(first) = focused.first().filter(|_| show) else {
            self.focus_id_tab.set_tooltip_text(None);
            set_class(&self.focus_id_tab, "focus-id-tab-volatile", false);
            self.focus_id_tab.set_visible(false);
            return false;
        };
        let target = focused.iter().find(|i| i.id.is_stored()).unwrap_or(first);
        let stacked = focused.len() > 1;
        let content = item_id_badge_content(target, stacked, 15);
        let copy_text = format_item_id_copy_text(focused);
        let has_copy = copy_text.is_some();
        self.focus_id_tab.append(&content);
        self.focus_id_tab
            .set_tooltip_text(format_item_id_tooltip(focused).as_deref());
        set_class(&self.focus_id_tab, "focus-id-tab-volatile", !has_copy);
        *self.focus_id_copy.borrow_mut() = copy_text;
        self.focus_id_tab.set_visible(true);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn make_viewer_top_bar(
        &self,
        focused: &[Item],
        title: String,
        viewer_id_badge: Option<&gtk::Box>,
        edit_state: Option<&gtk::Widget>,
        toolbar: Option<&gtk::Box>,
        nav: Option<FocusNav>,
        mode: FocusPreviewMode,
        preview: bool,
    ) -> (gtk::Box, Option<gtk::Label>) {
        let tx = &self.shell.tx;
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.set_widget_name("focus-viewer-bar");
        top.add_css_class("focus-viewer-bar");
        if let Some(badge) = viewer_id_badge {
            top.append(badge);
        }
        if let Some(state) = edit_state {
            top.append(state);
        }
        let title_widget = build_focus_title_widget(
            focused,
            title,
            "title-4",
            gtk::pango::EllipsizeMode::Middle,
            true,
            preview,
            tx,
            &self.title_edit_trigger,
        );
        top.append(&title_widget);
        if let Some(toolbar) = toolbar {
            top.append(toolbar);
        }
        let nav_lbl = nav.map(build_nav_pos_label);
        if let Some(lbl) = &nav_lbl {
            top.append(lbl);
        }
        top.append(&build_mode_switcher(mode, tx));
        top.append(&build_close_button(tx));
        (top, nav_lbl)
    }

    fn action_bar_available_width(&self, layout: CardLayout) -> i32 {
        let live_w = self.dimmer.width();
        let root_w = if live_w > 0 {
            live_w
        } else {
            self.host_width.get()
        };
        match layout {
            CardLayout::FixedMedium => {
                let card_w = focus_medium_card_size(root_w, 0).0;
                (card_w - 36).max(200)
            }
            CardLayout::Compact | CardLayout::Large | CardLayout::Viewer => {
                if root_w > 0 {
                    (root_w - 48).max(200)
                } else {
                    600
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn fill_image_viewer(
        &self,
        focused: &[Item],
        title: String,
        nav: Option<FocusNav>,
        viewer: PreparedImageViewer,
        stage_pin: Option<bool>,
        preview: bool,
        editability: &Editability,
    ) {
        self.apply_card_layout(CardLayout::Viewer);
        let viewer_id_badge = self.build_viewer_id_badge(focused);
        let toolbar = viewer.toolbar().clone();
        let (top, _) = self.make_viewer_top_bar(
            focused,
            title,
            viewer_id_badge.as_ref(),
            None,
            Some(&toolbar),
            nav,
            FocusPreviewMode::Large,
            preview,
        );
        top.add_css_class("focus-hud-bar");

        let actions_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        actions_bar.set_widget_name("focus-hud-actions");
        actions_bar.add_css_class("focus-hud-bar");
        let avail_w = self.action_bar_available_width(CardLayout::Viewer);
        let row = self.build_dynamic_actions_row(
            focused,
            stage_pin,
            preview,
            false,
            editability,
            avail_w,
        );
        actions_bar.append(&row.root);
        *self.reflow.borrow_mut() = Some(Rc::new(move |w| {
            row.reflow(focus_actions_avail_width(w, 48))
        }));

        let nav_tx = nav.is_some().then(|| self.shell.tx.clone());
        let overlay = viewer.build_overlay(
            &top,
            &actions_bar,
            &[&self.nav_prev, &self.nav_next],
            nav_tx,
        );
        self.card.append(&overlay);
    }

    pub(super) fn fill_preview_focus(&self, spec: PreviewFocusSpec<'_>) {
        let layout = if spec.mode == FocusPreviewMode::Large {
            CardLayout::Large
        } else {
            CardLayout::FixedMedium
        };
        self.apply_card_layout(layout);
        let (top, nav_lbl) = self.make_viewer_top_bar(
            spec.focused,
            spec.title,
            None,
            spec.edit_state.as_ref(),
            spec.built.toolbar.as_ref(),
            spec.nav,
            spec.mode,
            spec.preview,
        );
        if spec.has_tab {
            let (_, tab_w, _, _) =
                self.focus_id_tab.measure(gtk::Orientation::Horizontal, -1);
            let pad_left = if layout == CardLayout::Large { 14 } else { 18 };
            top.set_margin_start(focus_top_bar_left_margin(tab_w, pad_left));
        }
        *self.active_editor.borrow_mut() = spec.built.editor;
        self.card.append(&top);
        self.card.append(&spec.built.body);
        let avail_w = self.action_bar_available_width(layout);
        let row = self.build_dynamic_actions_row(
            spec.focused,
            spec.stage_pin,
            spec.preview,
            spec.editing,
            spec.editability,
            avail_w,
        );
        self.card.append(&row.root);
        if layout == CardLayout::FixedMedium {
            let live_w = self.dimmer.width();
            let root_w = if live_w > 0 {
                live_w
            } else {
                self.host_width.get()
            };
            let initial_card_w = focus_medium_card_size(root_w, 0).0;
            let (show_tb, show_nav) = focus_top_bar_visibility(initial_card_w);
            if let Some(tb) = &spec.built.toolbar {
                tb.set_visible(show_tb);
            }
            if let Some(lbl) = &nav_lbl {
                lbl.set_visible(show_nav);
            }
            let tb_weak = spec.built.toolbar.as_ref().map(|w| w.downgrade());
            let nav_weak = nav_lbl.as_ref().map(|w| w.downgrade());
            *self.reflow.borrow_mut() = Some(Rc::new(move |w| {
                let mut changed = row.reflow(focus_actions_avail_width(w, 36));
                let (show_tb, show_nav) = focus_top_bar_visibility(w);
                if let Some(tb) = tb_weak.as_ref().and_then(|t| t.upgrade()) {
                    if tb.is_visible() != show_tb {
                        tb.set_visible(show_tb);
                        changed = true;
                    }
                }
                if let Some(lbl) = nav_weak.as_ref().and_then(|n| n.upgrade()) {
                    if lbl.is_visible() != show_nav {
                        lbl.set_visible(show_nav);
                        changed = true;
                    }
                }
                changed
            }));
        } else {
            *self.reflow.borrow_mut() = Some(Rc::new(move |w| {
                row.reflow(focus_actions_avail_width(w, 48))
            }));
        }
    }

    pub(super) fn fill_icon_focus(&self, spec: IconFocusSpec<'_>) {
        let tx = &self.shell.tx;
        self.apply_card_layout(CardLayout::Compact);

        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.add_css_class("focus-compact-top-bar");
        top.set_halign(gtk::Align::End);
        if let Some(state) = spec.edit_state {
            top.append(&state);
        }
        if let Some(nav) = spec.nav {
            top.append(&build_nav_pos_label(nav));
        }
        top.append(&build_close_button(tx));
        self.card.append(&top);

        let is_stack = spec.focused.len() > 1;
        let header = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let paths: Vec<_> = spec.focused.iter().filter_map(item_path).collect();
        let drag_title = spec.title.clone();
        if is_stack {
            let icon = stack_icon_widget(48);
            icon.set_halign(gtk::Align::Center);
            icon.set_widget_name("focus-stack-icon");
            dnd::drag_source(&icon, move |_| {
                (!paths.is_empty())
                    .then(|| (drag_title.clone(), dnd::files(&paths)))
            });
            header.append(&icon);
        } else {
            let icon = gtk::Image::from_icon_name(icon_name(spec.first));
            icon.set_pixel_size(48);
            icon.set_widget_name("focus-fallback-icon");
            dnd::drag_source(&icon, move |_| {
                (!paths.is_empty())
                    .then(|| (drag_title.clone(), dnd::files(&paths)))
            });
            header.append(&icon);
        }
        let title_widget = build_focus_title_widget(
            spec.focused,
            spec.title,
            "title-2",
            gtk::pango::EllipsizeMode::Middle,
            false,
            spec.preview,
            tx,
            &self.title_edit_trigger,
        );
        header.append(&title_widget);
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
                    let member_title = item_title(item);
                    let member = if let Some(row) =
                        always_icon_tag_widget_for_text(
                            &member_title,
                            gtk::Align::Start,
                        ) {
                        let btn = gtk::Button::new();
                        btn.set_child(Some(&row));
                        btn.set_tooltip_text(Some(&member_title));
                        let tx = tx.clone();
                        btn.connect_clicked(move |_| tx.emit(msg.clone()));
                        btn
                    } else {
                        button(&member_title, tx, msg)
                    };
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
        let avail_w = self.action_bar_available_width(CardLayout::Compact);
        let row = self.build_dynamic_actions_row(
            spec.focused,
            spec.stage_pin,
            spec.preview,
            false,
            spec.editability,
            avail_w,
        );
        self.card.append(&row.root);
        *self.reflow.borrow_mut() = Some(Rc::new(move |w| {
            row.reflow(focus_actions_avail_width(w, 48))
        }));
    }
}
