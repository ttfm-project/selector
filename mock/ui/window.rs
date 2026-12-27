use std::cell::RefCell;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

pub(super) const WINDOW_DRAG_MARGIN: i32 = 28;

// GTK enables its own minimize and maximize buttons only when the compositor
// announces support for them, and the Weston used by WSLg never does.
fn maximize_icon(window: &gtk::Window) -> &'static str {
    if window.is_maximized() {
        "window-restore-symbolic"
    } else {
        "window-maximize-symbolic"
    }
}

fn toggle_maximized(window: &gtk::Window) {
    if window.is_maximized() {
        window.unmaximize();
    } else {
        window.maximize();
    }
}

fn follow_maximized(window: &gtk::Window, icon: &gtk::Button) {
    let icon = icon.downgrade();
    window.connect_maximized_notify(move |window| {
        if let Some(icon) = icon.upgrade() {
            icon.set_icon_name(maximize_icon(window));
        }
    });
}

pub(super) fn pack_window_buttons(header: &gtk::HeaderBar) {
    let maximize =
        window_button("window-maximize-symbolic", "最大化", toggle_maximized);
    let minimize =
        window_button("window-minimize-symbolic", "最小化", |window| {
            window.minimize();
        });
    header.pack_end(&maximize);
    header.pack_end(&minimize);
    let connected_win: RefCell<glib::WeakRef<gtk::Window>> = RefCell::default();
    let max_weak = maximize.downgrade();
    header.connect_realize(move |header| {
        let (Some(window), Some(max_btn)) = (
            header.root().and_downcast::<gtk::Window>(),
            max_weak.upgrade(),
        ) else {
            return;
        };
        if connected_win.borrow().upgrade().as_ref() == Some(&window) {
            return;
        }
        connected_win.replace(window.downgrade());
        follow_maximized(&window, &max_btn);
    });
}

fn window_button(
    icon: &str,
    tooltip: &str,
    action: impl Fn(&gtk::Window) + 'static,
) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(tooltip));
    button.set_valign(gtk::Align::Center);
    button.connect_clicked(move |button| {
        if let Some(window) = button.root().and_downcast::<gtk::Window>() {
            action(&window);
        }
    });
    button
}

// The header bar's window handle claims presses past the drag threshold,
// which cancels the drag sources of the query blocks. It stays active only
// for presses outside the query bar, so the window can still be moved.
pub(super) fn keep_window_handle_off_bar(
    header: &gtk::HeaderBar,
    bar: &gtk::Box,
) {
    let Some(handle) = header.first_child() else {
        return;
    };
    let controllers = handle.observe_controllers();
    let handle_controllers: Vec<_> = (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)
                .and_downcast::<gtk::EventController>()
        })
        .map(|controller| {
            let phase = controller.propagation_phase();
            (controller, phase)
        })
        .collect();
    let press = gtk::GestureClick::new();
    press.set_button(0);
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (target, bar) = (header.downgrade(), bar.downgrade());
    press.connect_pressed(move |_, _, x, y| {
        let (Some(target), Some(bar)) = (target.upgrade(), bar.upgrade())
        else {
            return;
        };
        let bar_w = bar.upcast::<gtk::Widget>();
        let inside_bar = target
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .is_some_and(|picked| {
                picked == bar_w || picked.is_ancestor(&bar_w)
            });
        for (controller, phase) in &handle_controllers {
            let next = if inside_bar {
                gtk::PropagationPhase::None
            } else {
                *phase
            };
            controller.set_propagation_phase(next);
        }
    });
    header.add_controller(press);
}
