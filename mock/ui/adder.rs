use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;

use super::{clear, scrolled, Ctx};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::query::partial_type;

const JOINS: [&str; 3] = ["&", "|", "-"];

const COMPARISONS: [(&str, &str); 6] = [
    ("一致", ""),
    ("^", "^"),
    (">", ">"),
    (">=", ">="),
    ("<", "<"),
    ("<=", "<="),
];

#[derive(Clone, Copy)]
pub struct Mode {
    pub tip: &'static str,
    pub join: &'static str,
    pub done: fn(&str, String) -> Msg,
    pub candidates: fn(&Db, &str) -> Vec<String>,
    pub compares: bool,
}

#[derive(Clone)]
struct Parts {
    ctx: Ctx,
    mode: Mode,
    tag_type: Rc<RefCell<String>>,
    comparison: Rc<Cell<&'static str>>,
    join: Rc<Cell<&'static str>>,
    join_part: gtk::Button,
    type_part: gtk::Button,
    label_part: gtk::Button,
}

impl Parts {
    fn set_type(&self, name: &str) {
        self.tag_type.replace(name.to_string());
        self.comparison.set("");
        self.type_part.set_label(name);
    }

    fn finish(&self, text: String) {
        self.ctx.panel.close();
        self.set_type("");
        let join = self.join.get();
        self.set_join(self.mode.join);
        self.ctx.tx.emit((self.mode.done)(join, text));
    }

    fn set_join(&self, operator: &'static str) {
        self.join.set(operator);
        self.join_part.set_label(operator);
    }

    fn offer_joins(self: &Rc<Self>) {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        for operator in JOINS {
            let choice = gtk::Button::with_label(operator);
            let parts = Rc::downgrade(self);
            choice.connect_clicked(move |_| {
                if let Some(parts) = parts.upgrade() {
                    parts.ctx.panel.close();
                    parts.set_join(operator);
                }
            });
            content.append(&choice);
        }
        self.ctx.panel.toggle(&self.join_part, &content);
    }

    fn choose_type(self: &Rc<Self>, text: &str) {
        match partial_type(text) {
            None => self.finish(text.trim().to_string()),
            Some("") => self.ctx.panel.close(),
            Some(name) => {
                self.set_type(name);
                self.offer(false, false);
            }
        }
    }

    fn label_prefix(&self) -> String {
        format!("{}:{}", self.tag_type.borrow(), self.comparison.get())
    }

    fn choose_label(&self, label: &str) {
        let label = label.trim();
        if !label.is_empty() {
            let needs_quotes = label.chars().any(|c| {
                c.is_whitespace() || c.is_control() || "&|()\"\\".contains(c)
            });
            let formatted = if needs_quotes {
                let esc = crate::model::tags::escape_ttql_quoted(label, false);
                format!("\"{esc}\"")
            } else {
                label.to_string()
            };
            self.finish(format!("{}{formatted}", self.label_prefix()));
        }
    }

    fn comparisons(&self, refill: &Rc<dyn Fn()>) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let mut group: Option<gtk::ToggleButton> = None;
        for (title, symbol) in COMPARISONS {
            let toggle = gtk::ToggleButton::with_label(title);
            toggle.set_group(group.as_ref());
            toggle.set_active(self.comparison.get() == symbol);
            group.get_or_insert_with(|| toggle.clone());
            let (chosen, refill) = (self.comparison.clone(), refill.clone());
            toggle.connect_toggled(move |toggle| {
                if toggle.is_active() {
                    chosen.set(symbol);
                    refill();
                }
            });
            row.append(&toggle);
        }
        row
    }

    fn offer(self: &Rc<Self>, types: bool, toggle: bool) {
        let types = types || self.tag_type.borrow().is_empty();
        let (anchor, hint, choose): (_, _, fn(&Rc<Parts>, &str)) = if types {
            let hint = "Type を選択 / 入力して Enter";
            (&self.type_part, hint, Self::choose_type)
        } else {
            (
                &self.label_part,
                "値を選択 / 入力して Enter",
                |parts, label| parts.choose_label(label),
            )
        };
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(hint));
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let (parts_w, shown_w, typed_w) =
            (Rc::downgrade(self), list.downgrade(), entry.downgrade());
        let fill: Rc<dyn Fn()> = Rc::new(move || {
            let (Some(parts), Some(shown), Some(typed)) =
                (parts_w.upgrade(), shown_w.upgrade(), typed_w.upgrade())
            else {
                return;
            };
            clear(&shown);
            let prefix = match types {
                true => String::new(),
                false => parts.label_prefix(),
            };
            let query = format!("{prefix}{}", typed.text());
            let values = (parts.mode.candidates)(&parts.ctx.db, &query);
            if values.is_empty() {
                shown.append(&gtk::Label::new(Some("候補なし")));
            }
            for value in values {
                let text = value.strip_prefix(prefix.as_str());
                let text = text.unwrap_or(&value).to_string();
                let label = gtk::Label::new(Some(&text));
                label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                label.set_max_width_chars(34);
                let choice = gtk::Button::new();
                choice.set_child(Some(&label));
                let parts_c = Rc::downgrade(&parts);
                choice.connect_clicked(move |_| {
                    if let Some(parts) = parts_c.upgrade() {
                        choose(&parts, &text);
                    }
                });
                shown.append(&choice);
            }
        });
        fill();
        let refill = fill.clone();
        entry.connect_changed(move |_| refill());
        let parts_a = Rc::downgrade(self);
        entry.connect_activate(move |entry| {
            if let Some(parts) = parts_a.upgrade() {
                choose(&parts, &entry.text());
            }
        });
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.append(&entry);
        if !types && self.mode.compares {
            content.append(&self.comparisons(&fill));
        }
        let scroller = scrolled(&list, false);
        scroller.set_size_request(280, 220);
        content.append(&scroller);
        let panel = &self.ctx.panel;
        if toggle {
            panel.toggle(anchor, &content);
        } else {
            panel.open(anchor, 0.0, f64::from(anchor.height()), &content);
        }
    }
}

#[derive(Clone)]
pub struct Adder {
    pub root: gtk::Box,
    parts: Rc<Parts>,
}

impl Adder {
    pub fn new(ctx: &Ctx, mode: Mode) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.set_halign(gtk::Align::Start);
        root.set_tooltip_text(Some(mode.tip));
        let pill = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        pill.add_css_class("query-block");
        let type_part = gtk::Button::new();
        let label_part = gtk::Button::new();
        let join_part = gtk::Button::new();
        root.add_css_class("adder-faint");
        join_part.set_widget_name("query-adder-join");
        join_part.add_css_class("flat");
        join_part.add_css_class("adder-join");
        join_part.set_tooltip_text(Some("結合方法を選択"));
        root.append(&join_part);
        pill.add_css_class("adder-block");
        type_part.add_css_class("adder-slot");
        label_part.add_css_class("adder-slot");
        type_part.add_css_class("flat");
        label_part.add_css_class("flat");
        pill.append(&type_part);
        pill.append(&gtk::Label::new(Some(":")));
        pill.append(&label_part);
        root.append(&pill);
        let parts = Rc::new(Parts {
            ctx: ctx.clone(),
            mode,
            tag_type: Rc::default(),
            comparison: Rc::new(Cell::new("")),
            join: Rc::new(Cell::new("")),
            join_part,
            type_part,
            label_part,
        });
        parts.set_type("");
        parts.set_join(mode.join);
        let offering = Rc::downgrade(&parts);
        parts.join_part.connect_clicked(move |_| {
            if let Some(p) = offering.upgrade() {
                p.offer_joins();
            }
        });
        let offering = Rc::downgrade(&parts);
        parts.type_part.connect_clicked(move |_| {
            if let Some(p) = offering.upgrade() {
                p.offer(true, true);
            }
        });
        let offering = Rc::downgrade(&parts);
        parts.label_part.connect_clicked(move |_| {
            if let Some(p) = offering.upgrade() {
                p.offer(false, true);
            }
        });
        Self { root, parts }
    }

    pub fn set_joinable(&self, joinable: bool) {
        self.parts.join_part.set_visible(joinable);
        if !joinable {
            self.parts.set_join(self.parts.mode.join);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.tag_type.borrow().is_empty()
    }

    pub fn selected_join(&self) -> &'static str {
        self.parts.join.get()
    }

    pub fn reset_join(&self) {
        self.parts.set_join(self.parts.mode.join);
    }

    pub fn offer_types(&self) {
        self.parts.offer(true, false);
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::{Adder, Mode};
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    fn dummy_candidates(_: &Db, _: &str) -> Vec<String> {
        vec!["project:".to_string(), "status:".to_string()]
    }

    #[test]
    fn adder_offer_has_no_strong_reference_cycle() {
        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let ctx = Ctx {
                tx,
                db,
                panel: panel.clone(),
            };
            let adder = Adder::new(
                &ctx,
                Mode {
                    tip: "test",
                    join: "&",
                    done: |_, _| Msg::Refresh,
                    candidates: dummy_candidates,
                    compares: true,
                },
            );
            overlay.set_child(Some(&adder.root));
            adder.offer_types();
            let weak_root = adder.root.downgrade();
            let weak_parts = Rc::downgrade(&adder.parts);
            let weak_panel = panel.downgrade();
            let weak_overlay = overlay.downgrade();
            let weak_entry = crate::widget_descendants(overlay.upcast_ref())
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Entry>().ok())
                .expect("offer popup entry must exist")
                .downgrade();
            drop(adder);
            drop(ctx);
            drop(panel);
            drop(overlay);
            assert!(
                weak_entry.upgrade().is_none(),
                "Adder popup Entry must not retain strong reference cycles"
            );
            assert!(
                weak_parts.upgrade().is_none(),
                "Adder Parts must not retain strong reference cycles"
            );
            assert!(
                weak_root.upgrade().is_none(),
                "Adder root must not retain strong reference cycles"
            );
            assert!(
                weak_panel.upgrade().is_none(),
                "Panel must not retain strong reference cycles"
            );
            assert!(
                weak_overlay.upgrade().is_none(),
                "Overlay must not be leaked by Panel"
            );

            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let anchor = gtk::Button::with_label("anchor");
            overlay.set_child(Some(&anchor));
            let btn = panel.button("OK", &tx, Msg::Refresh);
            let weak_btn = btn.downgrade();
            let weak_panel = panel.downgrade();
            let weak_overlay = overlay.downgrade();
            panel.open(&anchor, 0.0, 0.0, &btn);
            drop(btn);
            drop(anchor);
            drop(panel);
            drop(overlay);
            assert!(
                weak_btn.upgrade().is_none(),
                "Panel::button must not retain strong reference cycle"
            );
            assert!(
                weak_panel.upgrade().is_none(),
                "Panel must drop even when closed via drop"
            );
            assert!(
                weak_overlay.upgrade().is_none(),
                "Overlay must drop even when panel is still open"
            );
        });
    }
}
