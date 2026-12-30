//! Window chrome, top-level pane layout, input routing, status & clipboard.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::dnd;
use super::gtk_ext::focused_within;
use super::overlay::{Modal, Panel};
use super::UiShell;
use crate::app::{
    editor_key_action, focus_key_action, EditorKeyAction, KeyAction, Msg,
};

pub(crate) const WINDOW_DRAG_MARGIN: i32 = 28;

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

pub(crate) fn pack_window_buttons(header: &gtk::HeaderBar) {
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
pub(crate) fn keep_window_handle_off_bar(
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

/// Configure the footer status label to ellipsize long notes safely.
pub(crate) fn configure_status_label(status: &gtk::Label) {
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_hexpand(true);
    status.set_halign(gtk::Align::Fill);
    status.set_xalign(0.0);
    status.set_margin_start(6);
    status.set_margin_end(6);
}

/// Update both the status bar text and its full hover tooltip.
pub(crate) fn set_status_note(status: &gtk::Label, text: &str) {
    status.set_text(text);
    status.set_tooltip_text(Some(text));
}

/// Copy UTF-8 `text` onto the system clipboard for external applications.
pub(crate) fn copy_text_to_clipboard(display: &gdk::Display, text: &str) {
    display.clipboard().set_text(text);
}

/// Copy an image texture and its file path onto the system clipboard.
pub(crate) fn copy_image_to_clipboard(
    display: &gdk::Display,
    path: &Path,
) -> Result<(), String> {
    let file = gio::File::for_path(path);
    let texture = gdk::Texture::from_file(&file)
        .map_err(|error| format!("画像を読み込めません: {error}"))?;
    let provider = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&texture.to_value()),
        dnd::files(&[path.to_path_buf()]),
    ]);
    display
        .clipboard()
        .set_content(Some(&provider))
        .map_err(|error| format!("画像をコピーできません: {error}"))
}

/// Build the top-level window body layout and return `(content, center)`.
pub(crate) fn layout(
    list_root: &gtk::Box,
    stage_root: &gtk::Box,
    side_inspector: &gtk::Box,
    left_root: &gtk::Box,
    status: &gtk::Label,
) -> (gtk::Box, gtk::Box) {
    let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list_root.set_vexpand(true);
    center.append(list_root);
    center.append(stage_root);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_position(860);
    paned.set_resize_end_child(false);
    paned.set_shrink_end_child(false);
    paned.set_start_child(Some(&center));
    paned.set_end_child(Some(side_inspector));
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.append(left_root);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&paned);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&body);
    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    configure_status_label(status);
    content.append(status);
    (content, center)
}

fn is_click_inside_box(
    picked: Option<&gtk::Widget>,
    container: &gtk::Box,
    panel: &Panel,
) -> bool {
    let Some(widget) = picked else {
        return false;
    };
    if *widget == *container.upcast_ref::<gtk::Widget>()
        || widget.is_ancestor(container)
    {
        return true;
    }
    panel.is_open()
        && panel.is_inside_card(widget)
        && panel.is_anchored_inside(container)
}

pub(crate) fn is_click_inside_side(
    picked: Option<&gtk::Widget>,
    inspector: &gtk::Box,
    panel: &Panel,
) -> bool {
    is_click_inside_box(picked, inspector, panel)
}

pub(crate) fn is_click_inside_preview_area(
    picked: Option<&gtk::Widget>,
    center: &gtk::Box,
    inspector: &gtk::Box,
    panel: &Panel,
) -> bool {
    is_click_inside_box(picked, center, panel)
        || is_click_inside_box(picked, inspector, panel)
}

pub(crate) fn route_outside_side_clicks(
    window: &gtk::ApplicationWindow,
    center: &gtk::Box,
    inspector: &gtk::Box,
    shell: &UiShell,
    modal: &Modal,
    preview_active: &Rc<Cell<bool>>,
) {
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (win, center, inspector, panel, tx, modal, preview) = (
        window.downgrade(),
        center.downgrade(),
        inspector.downgrade(),
        shell.panel.downgrade(),
        shell.tx.clone(),
        modal.downgrade(),
        preview_active.clone(),
    );
    click.connect_pressed(move |gesture, _, x, y| {
        let (
            Some(win),
            Some(center),
            Some(inspector),
            Some(panel),
            Some(modal),
        ) = (
            win.upgrade(),
            center.upgrade(),
            inspector.upgrade(),
            panel.upgrade(),
            modal.upgrade(),
        )
        else {
            return;
        };
        if modal.is_open() {
            return;
        }
        let picked = gesture
            .widget()
            .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
        if preview.get()
            && !is_click_inside_preview_area(
                picked.as_ref(),
                &center,
                &inspector,
                &panel,
            )
        {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            tx.emit(Msg::CancelDeletePreview);
            return;
        }
        if !is_click_inside_side(picked.as_ref(), &inspector, &panel) {
            if focused_within(&inspector) {
                gtk::prelude::GtkWindowExt::set_focus(
                    &win,
                    None::<&gtk::Widget>,
                );
            }
            tx.emit(Msg::ClearUnpinnedFinder);
        }
    });
    window.add_controller(click);
}

pub(crate) fn route_keys(
    window: &gtk::ApplicationWindow,
    shell: &UiShell,
    modal: &Modal,
    focus_flag: &Rc<Cell<bool>>,
) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (panel, tx, modal, focus, focus_flag) = (
        shell.panel.downgrade(),
        shell.tx.clone(),
        modal.downgrade(),
        window.downgrade(),
        focus_flag.clone(),
    );
    keys.connect_key_pressed(move |_, key, _, state| {
        let (Some(panel), Some(modal), Some(focus)) =
            (panel.upgrade(), modal.upgrade(), focus.upgrade())
        else {
            return glib::Propagation::Proceed;
        };
        let widget = gtk::prelude::GtkWindowExt::focus(&focus);
        let typing = widget.as_ref().is_some_and(|w| w.is::<gtk::Text>());
        let editable_tv = widget
            .as_ref()
            .and_then(|w| w.downcast_ref::<gtk::TextView>())
            .filter(|tv| tv.is_editable());
        let text_selected = widget
            .as_ref()
            .and_then(|w| w.downcast_ref::<gtk::TextView>())
            .is_some_and(|tv| tv.buffer().has_selection());
        let overlaid = modal.is_open() || panel.is_open();
        match key {
            gdk::Key::Escape if modal.is_open() => {
                modal.cancel();
                return glib::Propagation::Stop;
            }
            gdk::Key::Escape if panel.cancel_inline_or_close() => {
                return glib::Propagation::Stop;
            }
            _ => {}
        }
        if let Some(tv) = editable_tv {
            return match editor_key_action(key, state, overlaid) {
                Some(EditorKeyAction::Save) => {
                    tx.emit(Msg::SaveInlineEdit);
                    glib::Propagation::Stop
                }
                Some(EditorKeyAction::Redo) => {
                    tv.buffer().redo();
                    glib::Propagation::Stop
                }
                Some(EditorKeyAction::Escape) => {
                    tx.emit(Msg::Escape);
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            };
        }
        if let Some(KeyAction::Emit(msg)) = focus_key_action(
            key,
            state,
            focus_flag.get(),
            text_selected,
            typing,
            overlaid,
        ) {
            tx.emit(msg);
            return glib::Propagation::Stop;
        }
        let in_textview =
            widget.as_ref().is_some_and(|w| w.is::<gtk::TextView>());
        let plain = !state.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SHIFT_MASK
                | gdk::ModifierType::SUPER_MASK,
        );
        if focus_flag.get() && !typing && !overlaid && !in_textview && plain {
            match key {
                gdk::Key::Up => {
                    tx.emit(Msg::FocusTagStepSelection(-1));
                    return glib::Propagation::Stop;
                }
                gdk::Key::Down => {
                    tx.emit(Msg::FocusTagStepSelection(1));
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
}
