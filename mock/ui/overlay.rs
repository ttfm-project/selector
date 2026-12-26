use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::{ancestor, clear, on_click, Tx};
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
    overlay: gtk::Overlay,
    backdrop: gtk::Box,
    card: gtk::Box,
    anchor: Rc<RefCell<Option<gtk::Widget>>>,
    dismissed: Rc<RefCell<Option<gtk::Widget>>>,
    closed: Rc<RefCell<Vec<Rc<dyn Fn()>>>>,
    inline_cancel: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    suspended: Rc<Cell<bool>>,
}

impl Panel {
    pub fn new(overlay: &gtk::Overlay) -> Self {
        let backdrop = backdrop(overlay, "panel-backdrop");
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        card.add_css_class("floating-panel");
        card.set_halign(gtk::Align::Start);
        card.set_valign(gtk::Align::Start);
        card.set_visible(false);
        overlay.add_overlay(&card);
        let panel = Self {
            overlay: overlay.clone(),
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
        let closing = panel.clone();
        press.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            clear_focus(&closing.backdrop);
            closing.close();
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
        self.anchor.take();
        self.dismissed.take();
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
        self.anchor.borrow().as_ref().is_some_and(|anchor| {
            anchor == container || anchor.is_ancestor(container)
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
        let anchor = self.anchor.take();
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
        let closes = self.dismissed.take().as_ref() == Some(anchor)
            || self.anchor.borrow().as_ref() == Some(anchor);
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
        self.place_card(anchor, 0.0, y, content.as_ref(), false, false, false);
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
    ) {
        self.close();
        self.anchor.replace(Some(anchor.as_ref().clone()));
        self.card.append(content);
        self.backdrop.set_visible(with_backdrop);
        self.card.set_visible(true);
        let at = gtk::graphene::Point::new(x as f32, y as f32);
        let point = anchor
            .compute_point(&self.overlay, &at)
            .unwrap_or_else(gtk::graphene::Point::zero);
        self.card.set_margin_start(0);
        self.card.set_margin_top(0);
        let (_, width, _, _) =
            self.card.measure(gtk::Orientation::Horizontal, -1);
        let (_, height, _, _) =
            self.card.measure(gtk::Orientation::Vertical, -1);
        let right = (self.overlay.width() - width - EDGE_MARGIN).max(0);
        let bottom = (self.overlay.height() - height - EDGE_MARGIN).max(0);
        let top = if above {
            point.y() as i32 - height - 6
        } else {
            point.y() as i32
        };
        self.card
            .set_margin_start((point.x() as i32).clamp(0, right));
        self.card.set_margin_top(top.clamp(0, bottom));
        if focus_card {
            self.card.child_focus(gtk::DirectionType::TabForward);
        }
    }

    fn wire_button(&self, button: &gtk::Button, tx: &Tx, msg: Msg) {
        let panel = self.clone();
        button.connect_clicked(move |_| panel.close());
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
    backdrop: gtk::Box,
    card: gtk::Box,
    header: gtk::Widget,
    answer: Rc<Cell<Option<Option<usize>>>>,
    primary_btn: Rc<RefCell<Option<gtk::Button>>>,
}

fn is_on_modal_backdrop(gesture: &gtk::GestureClick, x: f64, y: f64) -> bool {
    let picked = gesture
        .widget()
        .and_then(|bd| bd.pick(x, y, gtk::PickFlags::DEFAULT));
    picked.is_some_and(|w| {
        if ancestor(&w, |a| a.has_css_class("modal-card-bare")).is_some() {
            return ancestor(&w, |a| {
                a.has_css_class("dir-drop-standalone-card")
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

#[cfg(test)]
mod tests {
    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::Panel;

    fn run_suspend_and_open_above() {
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let anchor = gtk::Button::with_label("Stack");
        anchor.set_valign(gtk::Align::End);
        anchor.set_vexpand(true);
        base.append(&anchor);
        overlay.set_child(Some(&base));

        let _win = crate::test_window(600, 400, &overlay);

        assert!(panel.toggle_above(&anchor, &gtk::Label::new(Some("Balloon"))));
        assert!(panel.is_open());

        panel.suspend_for_drag();
        assert!(!panel.backdrop.is_visible());
        assert_eq!(panel.card.opacity(), 0.0);
        assert!(!panel.card.can_target());

        panel.close_inside(&base);
        assert!(panel.is_open(), "suspended drag panel must stay alive");

        panel.finish_drag();
        assert!(!panel.is_open());
        assert_eq!(panel.card.opacity(), 1.0);
        assert!(panel.card.can_target());
    }

    #[test]
    fn suspend_preserves_drag_source_and_toggle_above_opens_balloon() {
        crate::on_gtk_thread(run_suspend_and_open_above);
    }

    #[test]
    fn cancel_inline_or_close_allows_callback_to_clear_inline_cancel() {
        use std::cell::Cell;
        use std::rc::Rc;

        crate::on_gtk_thread(move || {
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let called = Rc::new(Cell::new(false));
            let (p_cb, c_cb) = (panel.clone(), called.clone());
            panel.set_inline_cancel(Some(Rc::new(move || {
                c_cb.set(true);
                p_cb.set_inline_cancel(None);
            })));
            assert!(panel.cancel_inline_or_close());
            assert!(called.get());
            assert!(!panel.cancel_inline_or_close());
        });
    }

    #[test]
    fn modal_set_primary_sensitive_tracks_active_primary_button() {
        crate::on_gtk_thread(move || {
            let overlay = gtk::Overlay::new();
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let modal = super::Modal::new(&overlay, &header);
            let primary = gtk::Button::with_label("コピー");
            modal.primary_btn.replace(Some(primary.clone()));

            modal.set_primary_sensitive(false);
            assert!(!primary.is_sensitive());
            modal.submit(0);
            assert!(modal.answer.get().is_none());

            modal.set_primary_sensitive(true);
            assert!(primary.is_sensitive());
            modal.submit(0);
            assert_eq!(modal.answer.get(), Some(Some(0)));
        });
    }

    #[test]
    fn modal_blocks_bar_controls_but_keeps_header_close_targetable() {
        use std::time::Duration;

        use relm4::gtk::glib;

        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::bar::Bar;
        use crate::ui::Ctx;

        crate::on_gtk_thread(move || {
            let overlay = gtk::Overlay::new();
            let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
            overlay.set_child(Some(&base));
            let db = std::rc::Rc::new(Db::with_samples().unwrap());
            let (tx, _rx) = relm4::channel::<Msg>();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let bar = Bar::new(&ctx);
            let modal = super::Modal::new(&overlay, &bar.controls);
            let _win = crate::test_window(900, 600, &overlay);
            let body = gtk::Label::new(Some("body"));

            let (modal_cb, controls_cb, header_cb) =
                (modal.clone(), bar.controls.clone(), bar.header.clone());
            let seen_targets =
                std::rc::Rc::new(std::cell::Cell::new((true, false)));
            let seen_cb = seen_targets.clone();
            glib::timeout_add_local_once(
                Duration::from_millis(20),
                move || {
                    seen_cb.set((
                        controls_cb.can_target(),
                        header_cb.can_target(),
                    ));
                    modal_cb.cancel();
                },
            );
            let answer = modal.ask_inline_actions(
                "タグのコピー",
                &body,
                "コピー",
                "キャンセル",
                false,
                true,
            );
            assert!(answer.is_none());
            assert_eq!(seen_targets.get(), (false, true));
            assert!(bar.controls.can_target());
            assert!(bar.header.can_target());
            assert!(!modal.card.has_css_class("modal-card-subtle"));
        });
    }

    #[test]
    fn modal_backdrop_outside_click_cancels_but_inside_press_drag_does_not() {
        use std::time::Duration;

        use relm4::gtk::gdk;
        use relm4::gtk::glib;

        let click_at = |w: &gtk::Widget, x: f64, y: f64| {
            let c = w.observe_controllers();
            let g = (0..c.n_items())
                .filter_map(|i| c.item(i))
                .find_map(|obj| {
                    obj.downcast::<gtk::GestureClick>()
                        .ok()
                        .filter(|gc| gc.button() == gdk::BUTTON_PRIMARY)
                })
                .expect("primary click gesture on modal backdrop");
            g.emit_by_name::<()>("pressed", &[&1_i32, &x, &y]);
            g.emit_by_name::<()>("released", &[&1_i32, &x, &y]);
        };
        let drag_from_to =
            |w: &gtk::Widget, sx: f64, sy: f64, ex: f64, ey: f64| {
                let c = w.observe_controllers();
                let g = (0..c.n_items())
                    .filter_map(|i| c.item(i))
                    .find_map(|obj| {
                        obj.downcast::<gtk::GestureClick>()
                            .ok()
                            .filter(|gc| gc.button() == gdk::BUTTON_PRIMARY)
                    })
                    .expect("primary click gesture on modal backdrop");
                g.emit_by_name::<()>("pressed", &[&1_i32, &sx, &sy]);
                g.emit_by_name::<()>("released", &[&1_i32, &ex, &ey]);
            };

        crate::on_gtk_thread(move || {
            let overlay = gtk::Overlay::new();
            let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
            overlay.set_child(Some(&base));
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let modal = super::Modal::new(&overlay, &header);
            let _win = crate::test_window(900, 600, &overlay);
            let body = gtk::Label::new(Some("body"));

            let (modal_cb, bd_cb, card_cb) =
                (modal.clone(), modal.backdrop.clone(), modal.card.clone());
            let canceled_on_drag = std::rc::Rc::new(std::cell::Cell::new(true));
            let drag_flag = canceled_on_drag.clone();
            glib::timeout_add_local_once(
                Duration::from_millis(20),
                move || {
                    let b = card_cb.compute_bounds(&bd_cb).unwrap();
                    let cx = f64::from(b.x() + b.width() * 0.5);
                    let cy = f64::from(b.y() + b.height() * 0.5);
                    drag_from_to(bd_cb.upcast_ref(), cx, cy, 4.0, 4.0);
                    drag_flag.set(modal_cb.answer.get().is_some());
                    click_at(bd_cb.upcast_ref(), 4.0, 4.0);
                },
            );
            let answer =
                modal.run_custom_card(&body, true, None::<&gtk::Widget>);
            assert!(answer.is_none());
            assert!(!canceled_on_drag.get());
        });
    }

    #[test]
    fn modal_bare_card_cancels_on_gap_and_backdrop_but_not_on_standalone_card()
    {
        use std::cell::Cell;
        use std::rc::Rc;
        use std::time::Duration;

        use relm4::gtk::gdk;
        use relm4::gtk::glib;

        let click_at = |w: &gtk::Widget, x: f64, y: f64| {
            let c = w.observe_controllers();
            let g = (0..c.n_items())
                .filter_map(|i| c.item(i))
                .find_map(|obj| {
                    obj.downcast::<gtk::GestureClick>()
                        .ok()
                        .filter(|gc| gc.button() == gdk::BUTTON_PRIMARY)
                })
                .expect("primary click gesture on modal backdrop");
            g.emit_by_name::<()>("pressed", &[&1_i32, &x, &y]);
            g.emit_by_name::<()>("released", &[&1_i32, &x, &y]);
        };

        crate::on_gtk_thread(move || {
            let overlay = gtk::Overlay::new();
            let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
            overlay.set_child(Some(&base));
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let modal = super::Modal::new(&overlay, &header);
            let _win = crate::test_window(960, 680, &overlay);

            let row = gtk::Box::new(gtk::Orientation::Horizontal, 32);
            row.set_halign(gtk::Align::Center);
            let left = gtk::Button::with_label("Left");
            left.add_css_class("dir-drop-standalone-card");
            left.set_size_request(240, 200);
            let right = gtk::Button::with_label("Right");
            right.add_css_class("dir-drop-standalone-card");
            right.set_size_request(240, 200);
            row.append(&left);
            row.append(&right);

            modal.set_bare_card(true);
            let (m_cb, bd_cb, l_cb, r_cb) = (
                modal.clone(),
                modal.backdrop.clone(),
                left.clone(),
                right.clone(),
            );
            let card_canceled = Rc::new(Cell::new(true));
            let gap_canceled = Rc::new(Cell::new(false));
            let cc = card_canceled.clone();
            let gc = gap_canceled.clone();
            glib::timeout_add_local_once(
                Duration::from_millis(25),
                move || {
                    let lb = l_cb.compute_bounds(&bd_cb).unwrap();
                    let rb = r_cb.compute_bounds(&bd_cb).unwrap();
                    click_at(
                        bd_cb.upcast_ref(),
                        f64::from(lb.x() + lb.width() * 0.5),
                        f64::from(lb.y() + lb.height() * 0.5),
                    );
                    click_at(
                        bd_cb.upcast_ref(),
                        f64::from(rb.x() + rb.width() * 0.5),
                        f64::from(rb.y() + rb.height() * 0.5),
                    );
                    cc.set(m_cb.answer.get().is_some());

                    let gap_x = f64::from((lb.x() + lb.width() + rb.x()) * 0.5);
                    let gap_y = f64::from(lb.y() + lb.height() * 0.5);
                    click_at(bd_cb.upcast_ref(), gap_x, gap_y);
                    gc.set(m_cb.answer.get().is_some());
                },
            );
            let answer =
                modal.run_custom_card(&row, true, None::<&gtk::Widget>);
            assert!(answer.is_none());
            assert!(!card_canceled.get());
            assert!(gap_canceled.get());
            assert!(!modal.card.has_css_class("modal-card-bare"));
            assert_eq!(modal.card.size_request(), (480, -1));
        });
    }
}
