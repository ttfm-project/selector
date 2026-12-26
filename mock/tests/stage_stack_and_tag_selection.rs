mod compaction;
mod dnd_inspector;
mod finder_trash;
mod shelf;

pub(super) use std::cell::RefCell;
pub(super) use std::rc::Rc;
pub(super) use std::time::{Duration, Instant};

pub(super) use relm4::gtk;
pub(super) use relm4::gtk::prelude::*;
pub(super) use relm4::gtk::{gdk, glib};
pub(super) use ttfm::types::{ItemId, SType};
pub(super) use ttfm::{Item, SearchOptions, TagType, TypedTag};

pub(super) use super::helpers::{
    descendants, drain, listen, named as named_widget, pump, AlwaysConfirm,
    ScopedCss,
};
pub(super) use crate::app::{
    blocked_by_delete_preview, blocked_by_focus, inspector_targets_for,
    is_click_inside_preview_area, key_action, resolve_focused_items,
    ChipTarget, KeyAction, LeftPaneMsg, Msg, QueryApplyMode, SingleChip,
    StageClickOutcome, StageShelf, Staged,
};
pub(super) use crate::assert_replace_mode_icon;
pub(super) use crate::drops::{
    should_auto_demote_stage_drop, side_filter_drop_target,
    side_tag_drop_action, staged_payload_id, SideTagAction,
};
pub(super) use crate::model::db::{Db, TagCursor, TagFilter, TAG_PAGE};
pub(super) use crate::model::query::{
    analyze_query_chips, remove_or_tag, remove_or_type, ChipQueryRole,
    QueryBar, STAR_QUERY,
};
pub(super) use crate::model::tags::{
    format_tag_display, item_all_tags, item_title, parse_tag, virtual_tag_item,
    virtual_type_item,
};
pub(super) use crate::model::ui_prefs::UiPrefsStore;
pub(super) use crate::test_support::TempHome;
pub(super) use crate::ui::bar::Bar;
pub(super) use crate::ui::dnd::{
    active_drag, can_accept_drop, extract_cut_types, is_drag_blocked,
    is_focus_active, preview_type_tab_hover, set_active_badge, set_active_drag,
    set_focus_active, Origin, Payload, Zone,
};
pub(super) use crate::ui::items::{DeleteBannerIcon, Items};
pub(super) use crate::ui::overlay::Panel;
pub(super) use crate::ui::side::{ClickMods, Side, SideTab, TagList};
pub(super) use crate::ui::style::MOCK_CSS;
pub(super) use crate::ui::Ctx;

pub(super) fn setup() -> (Ctx, gtk::Overlay, Rc<RefCell<Vec<Msg>>>) {
    let db = Db::shared_samples();
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let seen = listen(rx);
    (ctx, overlay, seen)
}

pub(super) fn setup_mutable() -> (Ctx, gtk::Overlay, Rc<RefCell<Vec<Msg>>>) {
    let db = Rc::new(Db::with_samples().unwrap());
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let seen = listen(rx);
    (ctx, overlay, seen)
}

pub(super) fn stage_chip_buttons(stage: &gtk::Box) -> Vec<gtk::Button> {
    let scroller = descendants(stage.upcast_ref())
        .into_iter()
        .find(|w| w.widget_name() == "stage-collapsed-scroll")
        .expect("collapsed stage scroller must exist");
    descendants(&scroller)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .collect()
}

pub(super) fn floating_panel(overlay: &gtk::Overlay) -> gtk::Box {
    descendants(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .and_downcast::<gtk::Box>()
        .expect("floating panel must exist")
}

pub(super) fn find_click_for_button(
    widget: &gtk::Widget,
    button: u32,
) -> gtk::GestureClick {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .filter_map(|obj| obj.downcast::<gtk::GestureClick>().ok())
        .find(|c| c.button() == button)
        .unwrap_or_else(|| {
            panic!("widget must have GestureClick for button {button}")
        })
}

pub(super) fn click_chip(widget: &gtk::Widget) {
    let click = find_click_for_button(widget, gdk::BUTTON_PRIMARY);
    click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
    click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
}

pub(super) fn press_chip(widget: &gtk::Widget) {
    let click = find_click_for_button(widget, gdk::BUTTON_PRIMARY);
    click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
}

pub(super) fn right_click_widget(widget: &gtk::Widget) {
    let click = find_click_for_button(widget, gdk::BUTTON_SECONDARY);
    click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
}

pub(super) fn has_chip_text(widget: &gtk::Widget, text: &str) -> bool {
    widget.tooltip_text().as_deref() == Some(text)
        || widget
            .downcast_ref::<gtk::Label>()
            .is_some_and(|l| l.label() == text)
}

pub(super) fn find_tag_chip(inspector: &gtk::Box, text: &str) -> gtk::Widget {
    descendants(inspector.upcast_ref())
        .into_iter()
        .find(|w| {
            has_chip_text(w, text)
                && (w.has_css_class("tag-chip")
                    || w.has_css_class("tag-chip-selected")
                    || w.has_css_class("tag-chip-forbidden"))
        })
        .unwrap_or_else(|| panic!("tag chip {text} must exist"))
}

pub(super) fn visible_label_identicons(
    root: &gtk::Widget,
) -> Vec<gtk::DrawingArea> {
    descendants(root)
        .into_iter()
        .filter(|w| w.has_css_class("label-identicon") && w.is_visible())
        .filter_map(|w| w.downcast::<gtk::DrawingArea>().ok())
        .collect()
}

pub(super) fn visible_label_texts(root: &gtk::Widget) -> Vec<String> {
    descendants(root)
        .into_iter()
        .filter(|w| w.is_visible())
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .map(|l| l.label().to_string())
        .collect()
}

pub(super) fn item_card_widget(root: &gtk::Box, item: &Item) -> gtk::Widget {
    let target = item.id.to_string();
    descendants(root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("item-card") && w.widget_name() == target)
        .unwrap_or_else(|| panic!("item card for {target} must exist"))
}

pub(super) fn focus_card_buttons(root: &gtk::Box) -> Vec<gtk::Button> {
    let card = descendants(root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .expect("focus card must exist");
    descendants(&card)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .collect()
}

pub(super) fn button_text(button: &gtk::Button) -> Option<String> {
    if let Some(label) = button.label() {
        return Some(label.to_string());
    }
    descendants(button.upcast_ref())
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Label>().ok())
        .map(|l| l.text().to_string())
}

pub(super) fn button_with_label<'a>(
    buttons: &'a [gtk::Button],
    label: &str,
) -> &'a gtk::Button {
    buttons
        .iter()
        .find(|b| button_text(b).as_deref() == Some(label))
        .unwrap_or_else(|| panic!("button '{label}' must exist"))
}

pub(super) fn panel_button_labels(overlay: &gtk::Overlay) -> Vec<String> {
    let panel = floating_panel(overlay);
    descendants(panel.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .filter_map(|b| b.label().map(|s| s.to_string()))
        .collect()
}

pub(super) fn click_panel_button(overlay: &gtk::Overlay, label: &str) {
    let panel = floating_panel(overlay);
    let btn = descendants(panel.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|b| b.label().as_deref() == Some(label))
        .unwrap_or_else(|| panic!("panel button '{label}' must exist"));
    btn.emit_clicked();
}

pub(super) fn find_motion_controller(
    widget: &gtk::Widget,
) -> gtk::EventControllerMotion {
    let ctrls = widget.observe_controllers();
    for index in 0..ctrls.n_items() {
        let item = ctrls.item(index);
        if let Some(motion) = item.and_downcast::<gtk::EventControllerMotion>()
        {
            return motion;
        }
    }
    panic!("missing EventControllerMotion");
}

pub(super) fn attached_wrap_counts(frame: &gtk::Widget) -> (usize, usize) {
    let exp = named_widget(frame, "selected-tags-expander")
        .downcast::<gtk::Expander>()
        .unwrap();
    let wrap = exp.child().unwrap();
    let mut total = 0usize;
    let mut visible = 0usize;
    let mut cur = wrap.first_child();
    while let Some(child) = cur {
        total += 1;
        if child.is_visible() {
            visible += 1;
        }
        cur = child.next_sibling();
    }
    (total, visible)
}
