//! Reusable GTK widget, layout, click, context-menu, and drawing helpers.

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use super::overlay::Panel;
use super::{Tx, UiShell};
use crate::app::Msg;

pub fn on_click(button: &gtk::Button, tx: &Tx, msg: Msg) {
    let tx = tx.clone();
    button.connect_clicked(move |_| tx.emit(msg.clone()));
}

pub fn button(label: &str, tx: &Tx, msg: Msg) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    on_click(&button, tx, msg);
    button
}

pub fn icon_button(icon: &str, tip: &str, tx: &Tx, msg: Msg) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(tip));
    on_click(&button, tx, msg);
    button
}

pub fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

pub fn focused_within(widget: &impl IsA<gtk::Widget>) -> bool {
    widget.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
}

pub fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn scrolled(
    child: &impl IsA<gtk::Widget>,
    horizontal: bool,
) -> gtk::ScrolledWindow {
    let (auto, never) = (gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    let scroller = gtk::ScrolledWindow::new();
    if horizontal {
        scroller.set_policy(auto, never);
    } else {
        scroller.set_policy(never, auto);
    }
    scroller.set_propagate_natural_width(false);
    scroller.set_hexpand(horizontal);
    scroller.set_vexpand(!horizontal);
    scroller.set_child(Some(child));
    scroller
}

pub fn ancestor(
    widget: &gtk::Widget,
    matches: impl Fn(&gtk::Widget) -> bool,
) -> Option<gtk::Widget> {
    let mut current = Some(widget.clone());
    while let Some(node) = current {
        if matches(&node) {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

/// Attach a secondary-click floating menu builder to `widget`.
pub fn context_menu(
    widget: &impl IsA<gtk::Widget>,
    shell: &UiShell,
    build: impl Fn(&Panel, &Tx) -> Option<gtk::Box> + 'static,
) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    let UiShell { panel, tx } = shell.clone();
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let (Some(menu), Some(anchor)) = (build(&panel, &tx), gesture.widget())
        else {
            return;
        };
        panel.open(&anchor, x, y, &menu);
    });
    widget.add_controller(click);
}

fn draw_stack_icon(
    cr: &gtk::cairo::Context,
    fg: gdk::RGBA,
    width: i32,
    height: i32,
) {
    let side = f64::from(width.min(height));
    let box_sz = side * 0.54;
    let step = side * 0.16;
    let base_x = (f64::from(width) - box_sz - step * 2.0) * 0.5;
    let base_y = (f64::from(height) - box_sz - step * 2.0) * 0.5;
    cr.set_line_width((side * 0.065).max(1.3));
    for layer in [2.0, 1.0, 0.0] {
        let x = base_x + layer * step;
        let y = base_y + (2.0 - layer) * step;
        cr.rectangle(x, y, box_sz, box_sz);
        cr.set_source_rgba(0.18, 0.24, 0.34, 0.92);
        // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
        let _ = cr.fill_preserve();
        cr.set_source_rgba(
            f64::from(fg.red()),
            f64::from(fg.green()),
            f64::from(fg.blue()),
            0.9,
        );
        // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
        let _ = cr.stroke();
    }
}

/// Build a DrawingArea painting the 3-layered square stack icon at `size` px.
pub fn stack_icon_widget(size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_draw_func(|area, cr, w, h| {
        draw_stack_icon(cr, area.color(), w, h)
    });
    area
}

/// Build a centered stack icon with a top-right item-count badge overlay.
pub fn stack_icon_with_badge(size: i32, count: usize) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    overlay.set_halign(gtk::Align::Center);
    overlay.set_valign(gtk::Align::Center);

    let icon = stack_icon_widget(size);
    icon.set_margin_start(10);
    icon.set_margin_end(10);
    overlay.set_child(Some(&icon));

    let badge = gtk::Label::new(Some(&count.to_string()));
    badge.set_widget_name("stack-count-badge");
    badge.add_css_class("decal-stack-badge");
    badge.set_halign(gtk::Align::End);
    badge.set_valign(gtk::Align::Start);
    overlay.add_overlay(&badge);
    overlay
}
