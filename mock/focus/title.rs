use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::Item;

use super::preview::Editability;
use crate::app::Msg;
use crate::domain::identicon::parse_always_icon_tag_text;
use crate::domain::tags::item_path;
use crate::kit::dnd;
use crate::kit::identicon::always_icon_tag_widget;
use crate::kit::Tx;

#[allow(clippy::too_many_arguments)]
pub(super) fn build_focus_title_widget(
    focused: &[Item],
    title: String,
    title_class: &str,
    ellipsize: gtk::pango::EllipsizeMode,
    hexpand: bool,
    preview: bool,
    tx: &Tx,
    edit_trigger: &Rc<RefCell<Option<Rc<dyn Fn()>>>>,
) -> gtk::Widget {
    let editable = focused.len() == 1 && focused[0].id.is_stored() && !preview;
    let slot = gtk::Stack::new();
    slot.set_widget_name("focus-title-slot");
    slot.set_transition_type(gtk::StackTransitionType::None);
    slot.set_hhomogeneous(true);
    slot.set_vhomogeneous(true);
    slot.set_hexpand(true);
    slot.set_halign(gtk::Align::Fill);
    slot.set_valign(gtk::Align::Center);

    let display_widget: gtk::Widget =
        if let Some((prefix, lbl)) = parse_always_icon_tag_text(&title) {
            let align = if hexpand {
                gtk::Align::Start
            } else {
                gtk::Align::Center
            };
            let row = always_icon_tag_widget(prefix, lbl, align);
            row.set_widget_name("focus-title-label");
            if let Some(head) = row.first_child() {
                head.add_css_class(title_class);
            }
            row.set_hexpand(hexpand);
            row.set_tooltip_text(Some(&title));
            row.upcast()
        } else {
            let label = gtk::Label::new(Some(&title));
            label.set_widget_name("focus-title-label");
            label.add_css_class(title_class);
            label.set_hexpand(hexpand);
            label.set_halign(if hexpand {
                gtk::Align::Start
            } else {
                gtk::Align::Center
            });
            label.set_ellipsize(ellipsize);
            label.upcast()
        };
    let paths: Vec<_> = focused.iter().filter_map(item_path).collect();
    let drag_title = title.clone();
    dnd::drag_source(&display_widget, move |_| {
        (!paths.is_empty()).then(|| (drag_title.clone(), dnd::files(&paths)))
    });
    slot.add_named(&display_widget, Some("label"));
    slot.set_visible_child_name("label");

    if !editable {
        return slot.upcast();
    }
    display_widget.add_css_class("focus-title-editable");
    let tip = if parse_always_icon_tag_text(&title).is_some() {
        format!("{title}\nクリックして名前を変更")
    } else {
        "クリックして名前を変更".to_string()
    };
    display_widget.set_tooltip_text(Some(&tip));

    let entry = gtk::Entry::new();
    entry.set_widget_name("focus-title-entry");
    entry.add_css_class("focus-title-entry");
    entry.add_css_class(title_class);
    entry.set_width_chars(1);
    entry.set_hexpand(true);
    entry.set_halign(gtk::Align::Fill);
    if !hexpand {
        gtk::prelude::EditableExt::set_alignment(&entry, 0.5);
    }
    slot.add_named(&entry, Some("entry"));

    let target_id = focused[0].id;
    let editing = Rc::new(Cell::new(false));
    let enter_edit: Rc<dyn Fn()> = {
        let (slot_enter, entry_enter, editing_enter, title_enter) = (
            slot.downgrade(),
            entry.downgrade(),
            editing.clone(),
            title.clone(),
        );
        Rc::new(move || {
            let (Some(slot_w), Some(entry_w)) =
                (slot_enter.upgrade(), entry_enter.upgrade())
            else {
                return;
            };
            if editing_enter.replace(true) {
                return;
            }
            entry_w.set_text(&title_enter);
            slot_w.set_visible_child_name("entry");
            entry_w.grab_focus();
            entry_w.select_region(0, -1);
        })
    };
    *edit_trigger.borrow_mut() = Some(enter_edit.clone());
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    click.connect_released(move |_, _, _, _| enter_edit());
    display_widget.add_controller(click);

    let (slot_ok, editing_ok, tx_ok) =
        (slot.downgrade(), editing.clone(), tx.clone());
    entry.connect_activate(move |e| {
        if !editing_ok.replace(false) {
            return;
        }
        let next = e.text().to_string();
        if let Some(slot_w) = slot_ok.upgrade() {
            slot_w.set_visible_child_name("label");
        }
        tx_ok.emit(Msg::RenameFocusedItem(target_id, next));
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (slot_esc, editing_esc) = (slot.downgrade(), editing.clone());
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape && editing_esc.replace(false) {
            if let Some(slot_w) = slot_esc.upgrade() {
                slot_w.set_visible_child_name("label");
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    entry.add_controller(keys);

    let focus = gtk::EventControllerFocus::new();
    let (slot_blur, entry_blur, editing_blur, tx_blur, title_blur) = (
        slot.downgrade(),
        entry.downgrade(),
        editing,
        tx.clone(),
        title,
    );
    focus.connect_leave(move |_| {
        let (slot_idle, entry_idle, editing_idle, tx_idle, title_idle) = (
            slot_blur.clone(),
            entry_blur.clone(),
            editing_blur.clone(),
            tx_blur.clone(),
            title_blur.clone(),
        );
        glib::idle_add_local_once(move || {
            if !editing_idle.replace(false) {
                return;
            }
            let Some(entry_w) = entry_idle.upgrade() else {
                return;
            };
            let next = entry_w.text().to_string();
            if let Some(slot_w) = slot_idle.upgrade() {
                slot_w.set_visible_child_name("label");
            }
            if next.trim() != title_idle {
                tx_idle.emit(Msg::RenameFocusedItem(target_id, next));
            }
        });
    });
    entry.add_controller(focus);

    slot.upcast()
}

pub(super) fn build_edit_state_widget(
    focused: &[Item],
    editing: bool,
    preview: bool,
    editability: &Editability,
    tx: &Tx,
) -> (Option<gtk::Widget>, Option<gtk::Box>) {
    if preview || focused.len() != 1 {
        return (None, None);
    }
    if editing {
        let box_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        box_row.set_valign(gtk::Align::Center);
        let icon = gtk::Image::from_icon_name("document-edit-symbolic");
        icon.add_css_class("focus-edit-icon-active");
        icon.set_tooltip_text(Some("編集中"));
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.set_widget_name("focus-edit-dirty-dot");
        dot.add_css_class("focus-edit-dirty-dot");
        dot.set_valign(gtk::Align::Center);
        dot.set_tooltip_text(Some("未保存の変更があります"));
        dot.set_visible(false);
        box_row.append(&icon);
        box_row.append(&dot);
        return (Some(box_row.upcast()), Some(dot));
    }
    match editability {
        Editability::Editable => {
            let btn = gtk::Button::from_icon_name("document-edit-symbolic");
            btn.set_widget_name("focus-edit-state-btn");
            btn.add_css_class("flat");
            btn.add_css_class("focus-edit-state-btn");
            btn.add_css_class("focus-edit-icon-idle");
            btn.set_valign(gtk::Align::Center);
            btn.set_tooltip_text(Some("クリックで編集"));
            let tx = tx.clone();
            btn.connect_clicked(move |_| tx.emit(Msg::StartInlineEdit));
            (Some(btn.upcast()), None)
        }
        Editability::ReadOnly(reason) => {
            let icon =
                gtk::Image::from_icon_name("system-lock-screen-symbolic");
            icon.add_css_class("focus-edit-icon-locked");
            icon.set_valign(gtk::Align::Center);
            icon.set_tooltip_text(Some(&reason));
            (Some(icon.upcast()), None)
        }
        Editability::NotApplicable => (None, None),
    }
}
