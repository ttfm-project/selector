pub mod adder;
pub mod bar;
pub mod block;
pub mod dialogs;
pub mod dnd;
pub mod history_scale;
pub mod icon_picker;
pub mod identicon;
pub mod items;
pub mod left_pane;
pub mod overlay;
pub mod side;
pub mod style;
pub mod window;

use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use self::dnd::{Payload, Zone};
use self::overlay::Panel;
use crate::app::Msg;
use crate::model::db::Db;

pub type Tx = relm4::Sender<Msg>;

#[derive(Clone)]
pub struct Ctx {
    pub tx: Tx,
    pub db: Rc<Db>,
    pub panel: Panel,
}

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

pub fn chip(text: &str, class: &str) -> gtk::Button {
    let label = gtk::Label::new(Some(text));
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_max_width_chars(26);
    let chip = gtk::Button::new();
    chip.set_child(Some(&label));
    chip.set_tooltip_text(Some(text));
    chip.add_css_class(class);
    chip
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

pub fn delete_menu(
    widget: &impl IsA<gtk::Widget>,
    ctx: &Ctx,
    payload: impl Fn() -> Option<Payload> + 'static,
) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    let Ctx { panel, tx, .. } = ctx.clone();
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let (Some(payload), Some(anchor)) = (payload(), gesture.widget())
        else {
            return;
        };
        let delete = Msg::Dropped(payload, Zone::Trash);
        panel.open(&anchor, x, y, &panel.button("削除", &tx, delete));
    });
    widget.add_controller(click);
}
