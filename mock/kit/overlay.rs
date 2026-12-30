use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::gtk_ext::{ancestor, clear, on_click};
use super::Tx;
use crate::app::Msg;

const EDGE_MARGIN: i32 = 8;

fn backdrop(overlay: &gtk::Overlay, class: &str) -> gtk::Box {
    let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
    backdrop.add_css_class(class);
    backdrop.set_hexpand(true);
    backdrop.set_vexpand(true);
    backdrop.set_visible(false);
    overlay.add_overlay(&backdrop);
    backdrop
}

fn clear_focus(widget: &impl IsA<gtk::Widget>) {
    if let Some(window) = widget.root().and_downcast::<gtk::Window>() {
        gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
    }
}

// Popovers are separate windows that WSLg cannot place, so the panel and the
// modal dialog are drawn inside the main window.
#[derive(Clone)]
pub struct Panel {
    overlay: glib::WeakRef<gtk::Overlay>,
    #[cfg(test)]
    pub(super) backdrop: gtk::Box,
    #[cfg(not(test))]
    backdrop: gtk::Box,
    #[cfg(test)]
    pub(super) card: gtk::Box,
    #[cfg(not(test))]
    card: gtk::Box,
    anchor: Rc<RefCell<glib::WeakRef<gtk::Widget>>>,
    dismissed: Rc<RefCell<glib::WeakRef<gtk::Widget>>>,
    closed: Rc<RefCell<Vec<Rc<dyn Fn()>>>>,
    inline_cancel: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    suspended: Rc<Cell<bool>>,
}

#[derive(Clone)]
pub struct WeakPanel {
    overlay: glib::WeakRef<gtk::Overlay>,
    backdrop: glib::WeakRef<gtk::Box>,
    card: glib::WeakRef<gtk::Box>,
    anchor: std::rc::Weak<RefCell<glib::WeakRef<gtk::Widget>>>,
    dismissed: std::rc::Weak<RefCell<glib::WeakRef<gtk::Widget>>>,
    closed: std::rc::Weak<RefCell<Vec<Rc<dyn Fn()>>>>,
    inline_cancel: std::rc::Weak<RefCell<Option<Rc<dyn Fn()>>>>,
    suspended: std::rc::Weak<Cell<bool>>,
}

impl WeakPanel {
    pub fn upgrade(&self) -> Option<Panel> {
        Some(Panel {
            overlay: self.overlay.clone(),
            backdrop: self.backdrop.upgrade()?,
            card: self.card.upgrade()?,
            anchor: self.anchor.upgrade()?,
            dismissed: self.dismissed.upgrade()?,
            closed: self.closed.upgrade()?,
            inline_cancel: self.inline_cancel.upgrade()?,
            suspended: self.suspended.upgrade()?,
        })
    }
}

impl Panel {
    pub fn downgrade(&self) -> WeakPanel {
        WeakPanel {
            overlay: self.overlay.clone(),
            backdrop: self.backdrop.downgrade(),
            card: self.card.downgrade(),
            anchor: Rc::downgrade(&self.anchor),
            dismissed: Rc::downgrade(&self.dismissed),
            closed: Rc::downgrade(&self.closed),
            inline_cancel: Rc::downgrade(&self.inline_cancel),
            suspended: Rc::downgrade(&self.suspended),
        }
    }

    pub fn new(overlay: &gtk::Overlay) -> Self {
        let backdrop = backdrop(overlay, "panel-backdrop");
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        card.add_css_class("floating-panel");
        card.set_halign(gtk::Align::Start);
        card.set_valign(gtk::Align::Start);
        card.set_visible(false);
        overlay.add_overlay(&card);
        let panel = Self {
            overlay: overlay.downgrade(),
            backdrop,
            card,
            anchor: Rc::default(),
            dismissed: Rc::default(),
            closed: Rc::default(),
            inline_cancel: Rc::default(),
            suspended: Rc::default(),
        };
        let press = gtk::GestureClick::new();
        press.set_button(0);
        let closing = panel.downgrade();
        press.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            if let Some(closing) = closing.upgrade() {
                clear_focus(&closing.backdrop);
                closing.close();
            }
        });
        panel.backdrop.add_controller(press);
        panel
    }

    pub fn is_open(&self) -> bool {
        self.card.is_visible()
    }

    #[cfg(test)]
    pub fn suspend_for_drag(&self) {
        self.suspended.set(true);
        self.backdrop.set_visible(false);
        self.card.set_opacity(0.0);
        self.card.set_can_target(false);
    }

    #[cfg(test)]
    pub fn finish_drag(&self) {
        self.suspended.set(false);
        self.card.set_opacity(1.0);
        self.card.set_can_target(true);
        self.close();
    }

    pub fn close(&self) {
        let was_open = self.is_open();
        self.suspended.set(false);
        self.anchor.replace(glib::WeakRef::new());
        self.dismissed.replace(glib::WeakRef::new());
        clear(&self.card);
        self.card.set_opacity(1.0);
        self.card.set_can_target(true);
        self.card.set_visible(false);
        self.backdrop.set_visible(false);
        if was_open {
            let listeners = self.closed.borrow().clone();
            for listener in listeners {
                listener();
            }
        }
    }

    pub fn on_close(&self, closed: impl Fn() + 'static) {
        self.closed.borrow_mut().push(Rc::new(closed));
    }

    pub fn is_anchored_inside(
        &self,
        container: &impl IsA<gtk::Widget>,
    ) -> bool {
        let container = container.as_ref();
        self.anchor.borrow().upgrade().is_some_and(|anchor| {
            &anchor == container || anchor.is_ancestor(container)
        })
    }

    pub fn is_inside_card(&self, widget: &gtk::Widget) -> bool {
        *widget == *self.card.upcast_ref::<gtk::Widget>()
            || widget.is_ancestor(&self.card)
    }

    pub fn close_inside(&self, container: &impl IsA<gtk::Widget>) {
        if self.suspended.get() {
            return;
        }
        if self.is_anchored_inside(container) {
            self.close();
        }
    }

    // The header bar lies outside the backdrop, so a press there closes the
    // panel and remembers its anchor: pressing the anchor again must not
    // reopen the panel it has just closed.
    pub fn dismiss(&self) {
        let anchor = self.anchor.replace(glib::WeakRef::new());
        self.close();
        self.dismissed.replace(anchor);
    }

    fn toggle_with(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        content: &impl IsA<gtk::Widget>,
        open_fn: impl FnOnce(&Self, &gtk::Widget, &gtk::Widget),
    ) -> bool {
        let anchor = anchor.as_ref();
        let dismissed = self.dismissed.replace(glib::WeakRef::new());
        let closes = dismissed.upgrade().as_ref() == Some(anchor)
            || self.anchor.borrow().upgrade().as_ref() == Some(anchor);
        if closes {
            self.close();
            return false;
        }
        open_fn(self, anchor, content.as_ref());
        true
    }

    pub fn toggle(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        content: &impl IsA<gtk::Widget>,
    ) -> bool {
        let y = f64::from(anchor.height());
        self.toggle_with(anchor, content, |this, widget, body| {
            this.open(widget, 0.0, y, body);
        })
    }

    pub fn toggle_align_end(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        content: &impl IsA<gtk::Widget>,
    ) -> bool {
        let y = f64::from(anchor.height());
        self.toggle_with(anchor, content, |this, widget, body| {
            this.place_card(widget, 0.0, y, body, true, false, true, true);
        })
    }

    #[cfg(test)]
    pub fn toggle_above(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        content: &impl IsA<gtk::Widget>,
    ) -> bool {
        self.toggle_with(anchor, content, |this, widget, body| {
            this.open_above(widget, body);
        })
    }

    pub fn set_inline_cancel(&self, cancel: Option<Rc<dyn Fn()>>) {
        self.inline_cancel.replace(cancel);
    }

    pub fn cancel_inline_or_close(&self) -> bool {
        let cancel = self.inline_cancel.borrow_mut().take();
        if let Some(cancel) = cancel {
            cancel();
            return true;
        }
        if self.is_open() {
            self.close();
            return true;
        }
        false
    }

    pub fn open_inline_candidates(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        content: &impl IsA<gtk::Widget>,
    ) {
        let y = f64::from(anchor.height().max(24));
        self.place_card(
            anchor,
            0.0,
            y,
            content.as_ref(),
            false,
            false,
            false,
            false,
        );
    }

    #[cfg(test)]
    pub fn open_above(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        content: &impl IsA<gtk::Widget>,
    ) {
        self.open_at(anchor, 0.0, 0.0, content, true, true);
    }

    pub fn open(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        x: f64,
        y: f64,
        content: &impl IsA<gtk::Widget>,
    ) {
        self.open_at(anchor, x, y, content, true, false);
    }

    pub fn open_passive(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        x: f64,
        y: f64,
        content: &impl IsA<gtk::Widget>,
    ) {
        self.open_at(anchor, x, y, content, false, false);
    }

    fn open_at(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        x: f64,
        y: f64,
        content: &impl IsA<gtk::Widget>,
        focus_card: bool,
        above: bool,
    ) {
        self.place_card(
            anchor,
            x,
            y,
            content.as_ref(),
            focus_card,
            above,
            true,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn place_card(
        &self,
        anchor: &impl IsA<gtk::Widget>,
        x: f64,
        y: f64,
        content: &gtk::Widget,
        focus_card: bool,
        above: bool,
        with_backdrop: bool,
        align_end: bool,
    ) {
        self.close();
        self.anchor.replace(anchor.as_ref().downgrade());
        self.card.append(content);
        self.backdrop.set_visible(with_backdrop);
        self.card.set_visible(true);
        let anchor_x = if align_end {
            anchor.width() as f32
        } else {
            x as f32
        };
        let at = gtk::graphene::Point::new(anchor_x, y as f32);
        self.card.set_margin_start(0);
        self.card.set_margin_top(0);
        let (_, width, _, _) =
            self.card.measure(gtk::Orientation::Horizontal, -1);
        let (_, height, _, _) =
            self.card.measure(gtk::Orientation::Vertical, -1);
        let (point, right, bottom) = match self.overlay.upgrade() {
            Some(overlay) => {
                let point = anchor
                    .compute_point(&overlay, &at)
                    .unwrap_or_else(gtk::graphene::Point::zero);
                let right = (overlay.width() - width - EDGE_MARGIN).max(0);
                let bottom = (overlay.height() - height - EDGE_MARGIN).max(0);
                (point, right, bottom)
            }
            None => (gtk::graphene::Point::zero(), 0, 0),
        };
        let left = if align_end {
            (point.x() as i32) - width
        } else {
            point.x() as i32
        };
        let top = if above {
            point.y() as i32 - height - 6
        } else {
            point.y() as i32
        };
        self.card.set_margin_start(left.clamp(0, right));
        self.card.set_margin_top(top.clamp(0, bottom));
        if focus_card {
            self.card.child_focus(gtk::DirectionType::TabForward);
        }
    }

    fn wire_button(&self, button: &gtk::Button, tx: &Tx, msg: Msg) {
        let panel = self.downgrade();
        button.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() {
                panel.close();
            }
        });
        on_click(button, tx, msg);
    }

    pub fn button(&self, label: &str, tx: &Tx, msg: Msg) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        self.wire_button(&button, tx, msg);
        button
    }

    pub fn widget_button(
        &self,
        child: &impl IsA<gtk::Widget>,
        tx: &Tx,
        msg: Msg,
    ) -> gtk::Button {
        let button = gtk::Button::new();
        button.set_child(Some(child));
        self.wire_button(&button, tx, msg);
        button
    }
}

#[derive(Clone)]
pub struct Modal {
    #[cfg(test)]
    pub(super) backdrop: gtk::Box,
    #[cfg(not(test))]
    backdrop: gtk::Box,
    #[cfg(test)]
    pub(super) card: gtk::Box,
    #[cfg(not(test))]
    card: gtk::Box,
    header: gtk::Widget,
    #[cfg(test)]
    pub(super) answer: Rc<Cell<Option<Option<usize>>>>,
    #[cfg(not(test))]
    answer: Rc<Cell<Option<Option<usize>>>>,
    #[cfg(test)]
    pub(super) primary_btn: Rc<RefCell<Option<gtk::Button>>>,
    #[cfg(not(test))]
    primary_btn: Rc<RefCell<Option<gtk::Button>>>,
}

#[derive(Clone)]
pub struct WeakModal {
    backdrop: glib::WeakRef<gtk::Box>,
    card: glib::WeakRef<gtk::Box>,
    header: glib::WeakRef<gtk::Widget>,
    answer: std::rc::Weak<Cell<Option<Option<usize>>>>,
    primary_btn: std::rc::Weak<RefCell<Option<gtk::Button>>>,
}

impl WeakModal {
    pub fn upgrade(&self) -> Option<Modal> {
        Some(Modal {
            backdrop: self.backdrop.upgrade()?,
            card: self.card.upgrade()?,
            header: self.header.upgrade()?,
            answer: self.answer.upgrade()?,
            primary_btn: self.primary_btn.upgrade()?,
        })
    }

    pub fn cancel(&self) {
        if let Some(modal) = self.upgrade() {
            modal.cancel();
        }
    }

    pub fn submit(&self, index: usize) {
        if let Some(modal) = self.upgrade() {
            modal.submit(index);
        }
    }

    pub fn set_bare_card(&self, bare: bool) {
        if let Some(modal) = self.upgrade() {
            modal.set_bare_card(bare);
        }
    }

    pub fn set_primary_button(&self, btn: Option<gtk::Button>) {
        if let Some(modal) = self.upgrade() {
            modal.set_primary_button(btn);
        }
    }

    pub fn set_primary_sensitive(&self, sensitive: bool) {
        if let Some(modal) = self.upgrade() {
            modal.set_primary_sensitive(sensitive);
        }
    }

    pub fn set_card_width(&self, width: i32) {
        if let Some(modal) = self.upgrade() {
            modal.set_card_width(width);
        }
    }

    pub fn backdrop_width(&self) -> i32 {
        self.upgrade().map_or(0, |modal| modal.backdrop_width())
    }
}

fn is_on_modal_backdrop(gesture: &gtk::GestureClick, x: f64, y: f64) -> bool {
    let picked = gesture
        .widget()
        .and_then(|bd| bd.pick(x, y, gtk::PickFlags::DEFAULT));
    picked.is_some_and(|w| {
        if ancestor(&w, |a| a.has_css_class("modal-card-bare")).is_some() {
            return ancestor(&w, |a| {
                a.has_css_class("dir-drop-standalone-card")
                    || a.has_css_class("dir-drop-choice-col")
            })
            .is_none();
        }
        ancestor(&w, |a| a.has_css_class("modal-card")).is_none()
    })
}

impl Modal {
    pub fn new(overlay: &gtk::Overlay, header: &impl IsA<gtk::Widget>) -> Self {
        let backdrop = backdrop(overlay, "modal-backdrop");
        let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
        card.add_css_class("modal-card");
        card.set_halign(gtk::Align::Center);
        card.set_valign(gtk::Align::Center);
        card.set_vexpand(true);
        card.set_size_request(480, -1);
        backdrop.append(&card);
        let answer: Rc<Cell<Option<Option<usize>>>> = Rc::default();
        let pressed_outside = Rc::new(Cell::new(false));
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let pressed_flag = pressed_outside.clone();
        click.connect_pressed(move |gesture, _, x, y| {
            let outside = is_on_modal_backdrop(gesture, x, y);
            pressed_flag.set(outside);
            if outside {
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        let answer_cb = answer.clone();
        click.connect_released(move |gesture, _, x, y| {
            if pressed_outside.take() && is_on_modal_backdrop(gesture, x, y) {
                answer_cb.set(Some(None));
            }
        });
        backdrop.add_controller(click);
        Self {
            backdrop,
            card,
            header: header.as_ref().clone(),
            answer,
            primary_btn: Rc::default(),
        }
    }

    pub fn downgrade(&self) -> WeakModal {
        WeakModal {
            backdrop: self.backdrop.downgrade(),
            card: self.card.downgrade(),
            header: self.header.downgrade(),
            answer: Rc::downgrade(&self.answer),
            primary_btn: Rc::downgrade(&self.primary_btn),
        }
    }

    pub fn is_open(&self) -> bool {
        self.backdrop.is_visible()
    }

    pub fn cancel(&self) {
        self.answer.set(Some(None));
    }

    pub fn submit(&self, index: usize) {
        if index == 0
            && self
                .primary_btn
                .borrow()
                .as_ref()
                .is_some_and(|btn| !btn.is_sensitive())
        {
            return;
        }
        self.answer.set(Some(Some(index)));
    }

    pub fn set_bare_card(&self, bare: bool) {
        if bare {
            self.card.add_css_class("modal-card-bare");
            self.card.set_size_request(-1, -1);
        } else {
            self.card.remove_css_class("modal-card-bare");
            self.card.set_size_request(480, -1);
        }
    }

    pub fn set_primary_button(&self, btn: Option<gtk::Button>) {
        self.primary_btn.replace(btn);
    }

    pub fn set_primary_sensitive(&self, sensitive: bool) {
        if let Some(btn) = self.primary_btn.borrow().as_ref() {
            btn.set_sensitive(sensitive);
        }
    }

    pub fn set_card_width(&self, width: i32) {
        if !self.card.has_css_class("modal-card-bare") {
            self.card.set_size_request(width, -1);
        }
    }

    pub fn backdrop_width(&self) -> i32 {
        self.backdrop.width()
    }

    /// Run a modal loop with an arbitrary caller-supplied body widget.
    pub fn run_custom_card(
        &self,
        body: &impl IsA<gtk::Widget>,
        subtle: bool,
        focus_widget: Option<&gtk::Widget>,
    ) -> Option<usize> {
        clear(&self.card);
        if subtle {
            self.card.add_css_class("modal-card-subtle");
        } else {
            self.card.remove_css_class("modal-card-subtle");
        }
        self.primary_btn.replace(None);
        self.card.append(body);
        self.run_modal_loop(focus_widget)
    }

    fn answer_button(&self, label: &str, answer: Option<usize>) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        let slot = self.answer.clone();
        button.connect_clicked(move |_| slot.set(Some(answer)));
        self.card.append(&button);
        button
    }

    fn run_modal_loop(
        &self,
        focus_widget: Option<&gtk::Widget>,
    ) -> Option<usize> {
        self.answer.set(None);
        self.header.set_can_target(false);
        self.backdrop.set_visible(true);
        match focus_widget.filter(|w| w.is_sensitive()) {
            Some(widget) => {
                widget.grab_focus();
            }
            None => {
                self.card.child_focus(gtk::DirectionType::TabForward);
            }
        }
        let context = glib::MainContext::default();
        let mut answer = None;
        while answer.is_none() && self.backdrop.is_mapped() {
            context.iteration(true);
            answer = self.answer.take();
        }
        self.primary_btn.replace(None);
        clear(&self.card);
        self.backdrop.set_visible(false);
        self.card.remove_css_class("modal-card-subtle");
        self.set_bare_card(false);
        self.header.set_can_target(true);
        answer.flatten()
    }

    // ttfm asks its questions in the middle of an edit and waits for the
    // answer, so the dialog runs the main loop itself until one is given.
    pub fn ask(
        &self,
        title: &str,
        body: &impl IsA<gtk::Widget>,
        choices: &[String],
    ) -> Option<usize> {
        clear(&self.card);
        self.card.remove_css_class("modal-card-subtle");
        let heading = gtk::Label::new(Some(title));
        heading.add_css_class("title-2");
        self.card.append(&heading);
        self.card.append(body);
        self.primary_btn.replace(None);
        for (index, choice) in choices.iter().enumerate() {
            let button = self.answer_button(choice, Some(index));
            if index == 0 {
                button.add_css_class("suggested-action");
                self.primary_btn.replace(Some(button));
            }
        }
        self.answer_button("キャンセル", None);
        self.run_modal_loop(None)
    }

    pub fn ask_inline_actions(
        &self,
        title: &str,
        body: &impl IsA<gtk::Widget>,
        confirm_label: &str,
        cancel_label: &str,
        emphasize_primary: bool,
        subtle_title: bool,
    ) -> Option<usize> {
        clear(&self.card);
        let heading = gtk::Label::new(Some(title));
        if subtle_title {
            self.card.add_css_class("modal-card-subtle");
            heading.add_css_class("decal-title");
        } else {
            self.card.remove_css_class("modal-card-subtle");
            heading.add_css_class("title-2");
        }
        self.card.append(&heading);
        self.card.append(body);
        self.primary_btn.replace(None);

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        actions.set_widget_name("modal-actions-row");
        actions.add_css_class("modal-actions-row");
        actions.set_halign(gtk::Align::Center);

        let cancel_btn = gtk::Button::with_label(cancel_label);
        cancel_btn.set_widget_name("modal-cancel-btn");
        cancel_btn.add_css_class("modal-cancel-btn");
        let cancel_slot = self.answer.clone();
        cancel_btn.connect_clicked(move |_| cancel_slot.set(Some(None)));
        actions.append(&cancel_btn);

        let confirm_btn = gtk::Button::with_label(confirm_label);
        confirm_btn.set_widget_name("modal-confirm-btn");
        confirm_btn.add_css_class("modal-confirm-btn");
        if emphasize_primary {
            confirm_btn.add_css_class("suggested-action");
        }
        let confirm_slot = self.answer.clone();
        confirm_btn.connect_clicked(move |_| confirm_slot.set(Some(Some(0))));
        actions.append(&confirm_btn);

        self.primary_btn.replace(Some(confirm_btn.clone()));
        self.card.append(&actions);
        self.run_modal_loop(Some(confirm_btn.upcast_ref()))
    }

    pub fn ask_text(
        &self,
        title: &str,
        text: &str,
        choices: &[&str],
    ) -> Option<usize> {
        let label = gtk::Label::new(Some(text));
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_max_width_chars(50);
        let choices: Vec<String> =
            choices.iter().map(|choice| choice.to_string()).collect();
        self.ask(title, &label, &choices)
    }
}
