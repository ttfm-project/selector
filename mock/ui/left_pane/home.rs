use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::dnd::{self, Zone};
use super::super::{focused_within, scrolled, set_class};
use super::menus::{candidate_button, context_menu, home_menu, menu_box};
use super::model::{
    replaced, HomeRow, ACTIVE, ENTRY_ERROR, HOME_ICON, ICON_WIDTH, ROW_HEIGHT,
};
use super::{highlight, Inner};
use crate::app::{LeftPaneMsg, Msg};
use crate::model::query::{normalized, validate};

pub(super) struct HomeSection {
    pub(super) box_: gtk::Box,
    pub(super) icon: gtk::Button,
    pub(super) label: gtk::Label,
    pub(super) entry: gtk::Entry,
    pub(super) syncing: Rc<Cell<bool>>,
    pub(super) row: RefCell<HomeRow>,
}

impl HomeSection {
    pub(super) fn build(default_home: HomeRow) -> Self {
        let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        box_.set_widget_name("left-pane-home");
        box_.add_css_class("left-pane-row");
        box_.set_size_request(-1, ROW_HEIGHT);
        let icon = gtk::Button::from_icon_name(HOME_ICON);
        icon.set_focus_on_click(false);
        icon.add_css_class("flat");
        icon.add_css_class("left-pane-icon-btn");
        icon.set_size_request(ICON_WIDTH, ROW_HEIGHT);
        let label = gtk::Label::new(None);
        label.set_widget_name("left-pane-home-label");
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_visible(false);
        let entry = gtk::Entry::new();
        entry.set_widget_name("left-pane-home-entry");
        entry.set_width_chars(1);
        entry.set_hexpand(true);
        entry.set_visible(false);
        box_.append(&icon);
        box_.append(&label);
        box_.append(&entry);
        Self {
            box_,
            icon,
            label,
            entry,
            syncing: Rc::new(Cell::new(false)),
            row: RefCell::new(default_home),
        }
    }

    pub(super) fn is_editing(&self) -> bool {
        gtk::prelude::WidgetExt::is_visible(&self.entry)
    }

    pub(super) fn query(&self) -> String {
        self.row.borrow().query.clone()
    }
}

fn home_candidate_offset_y(allocated_height: i32, natural_height: i32) -> f64 {
    f64::from(allocated_height.max(natural_height).max(ROW_HEIGHT))
}

fn settle_on_idle(weak: Weak<Inner>) {
    glib::idle_add_local_once(move || {
        if let Some(inner) = weak.upgrade().filter(|i| i.home.is_editing()) {
            inner.settle_home_edit();
        }
    });
}

impl Inner {
    pub(super) fn connect_home(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.home.icon.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.ctx.tx.emit(Msg::SetQuery(inner.home.query()));
            }
        });
        let weak = Rc::downgrade(self);
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.connect_released(move |_, _, _, _| {
            if let Some(inner) = weak.upgrade() {
                inner.ctx.tx.emit(Msg::SetQuery(inner.home.query()));
            }
        });
        self.home.label.add_controller(click);
        self.connect_home_entry();
        let weak = Rc::downgrade(self);
        context_menu(&self.home.box_, &self.ctx, move |_| {
            let Some(inner) = weak.upgrade() else {
                return menu_box();
            };
            let menu = home_menu(
                &inner.ctx,
                &inner.home.row.borrow(),
                inner.expanded.get(),
            );
            menu
        });
        dnd::drop_target(&self.home.box_, &self.ctx.tx, || Zone::Home);
        let motion = gtk::DropControllerMotion::new();
        motion.connect_enter(|m, _, _| highlight(m, true));
        motion.connect_leave(|m| highlight(m, false));
        self.home.box_.add_controller(motion);
    }

    fn connect_home_entry(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.home.entry.connect_changed(move |_| {
            if let Some(inner) = weak.upgrade() {
                if !inner.home.syncing.get() {
                    inner.show_home_candidates();
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.home.entry.connect_activate(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.finish_home_edit(true);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| match weak.upgrade() {
            Some(inner) => inner.home_key(key),
            None => glib::Propagation::Proceed,
        });
        self.home.entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| settle_on_idle(weak.clone()));
        self.home.entry.add_controller(focus);
        let weak = Rc::downgrade(self);
        self.ctx
            .panel
            .on_close(move || settle_on_idle(weak.clone()));
    }

    pub(super) fn begin_home_edit(self: &Rc<Self>) {
        if self.home.is_editing() || !self.expanded.get() {
            return;
        }
        self.home.syncing.set(true);
        self.home.entry.set_text(&self.home.label.text());
        self.home.syncing.set(false);
        set_class(&self.home.entry, ENTRY_ERROR, false);
        self.home.label.set_visible(false);
        self.home.entry.set_visible(true);
        self.home.entry.grab_focus_without_selecting();
        self.home.entry.set_position(-1);
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(inner) = weak.upgrade() {
                inner.show_home_candidates();
            }
        });
    }

    fn show_home_candidates(&self) {
        if !self.home.is_editing() {
            return;
        }
        let candidates = self.ctx.db.panel_candidates(&self.home.entry.text());
        if candidates.is_empty() {
            self.ctx.panel.close();
            return;
        }
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for candidate in &candidates {
            let button = candidate_button(
                &self.ctx,
                &self.home.entry,
                &self.home.syncing,
                candidate,
            );
            list.append(&button);
        }
        let scroller = scrolled(&list, false);
        scroller.set_propagate_natural_height(true);
        scroller.set_max_content_height(200);
        scroller.set_size_request(240, -1);
        let x = f64::from(ICON_WIDTH + 10);
        let (_, nat_h, _, _) =
            self.home.box_.measure(gtk::Orientation::Vertical, -1);
        let y = home_candidate_offset_y(self.home.box_.height(), nat_h);
        self.ctx
            .panel
            .open_passive(&self.home.box_, x, y, &scroller);
    }

    fn home_key(self: &Rc<Self>, key: gdk::Key) -> glib::Propagation {
        if key != gdk::Key::Escape || !self.home.is_editing() {
            return glib::Propagation::Proceed;
        }
        self.finish_home_edit(false);
        glib::Propagation::Stop
    }

    fn settle_home_edit(self: &Rc<Self>) {
        if focused_within(&self.home.entry) || self.ctx.panel.is_open() {
            return;
        }
        self.finish_home_edit(true);
    }

    pub(super) fn cancel_home_edit(&self) {
        if !self.home.is_editing() {
            return;
        }
        self.home.entry.set_visible(false);
        set_class(&self.home.entry, ENTRY_ERROR, false);
        self.home.label.set_visible(self.expanded.get());
        self.ctx.panel.close();
    }

    fn finish_home_edit(self: &Rc<Self>, save: bool) {
        if !self.home.is_editing() {
            return;
        }
        let text = self.home.entry.text().to_string();
        let invalid = save && validate(normalized(&text)).is_err();
        set_class(&self.home.entry, ENTRY_ERROR, invalid);
        if invalid {
            return;
        }
        self.cancel_home_edit();
        if save {
            self.ctx.tx.emit(Msg::LeftPane(LeftPaneMsg::SetHome(text)));
        } else {
            self.shown_home.take();
            self.render();
        }
    }

    pub(super) fn render_home(&self, home: &HomeRow) {
        let expanded = self.expanded.get();
        let key = (home.clone(), expanded);
        if self.home.is_editing() || !replaced(&self.shown_home, key) {
            return;
        }
        self.home.row.replace(home.clone());
        set_class(&self.home.box_, ACTIVE, home.active);
        self.home.box_.set_tooltip_text(Some(&home.query));
        self.home.label.set_text(&home.query);
        self.home.label.set_visible(expanded);
        self.home.entry.set_visible(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_candidate_offset_y_prefers_natural_height_before_layout() {
        assert_eq!(
            home_candidate_offset_y(ROW_HEIGHT, ROW_HEIGHT + 2),
            f64::from(ROW_HEIGHT + 2)
        );
        assert_eq!(
            home_candidate_offset_y(ROW_HEIGHT + 8, ROW_HEIGHT + 2),
            f64::from(ROW_HEIGHT + 8)
        );
        assert_eq!(
            home_candidate_offset_y(0, ROW_HEIGHT - 10),
            f64::from(ROW_HEIGHT)
        );
    }
}
