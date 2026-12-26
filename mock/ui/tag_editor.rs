use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::dnd::Origin;
use super::{clear, focused_within, scrolled, Ctx};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::identicon::unquote_label;
use crate::model::tags::{
    build_replace_new_tag, can_change_tag_type, can_replace_tag,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditPart {
    Type,
    Label,
}

pub fn is_shift_tab_key(key: gdk::Key, state: gdk::ModifierType) -> bool {
    key == gdk::Key::ISO_Left_Tab
        || (key == gdk::Key::Tab
            && state.contains(gdk::ModifierType::SHIFT_MASK))
}

pub fn filter_type_candidates(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        let name = item.trim().trim_end_matches(':');
        if name.is_empty() || name.contains(':') {
            continue;
        }
        if !can_replace_tag(&TagType::from(name)) {
            continue;
        }
        let owned = name.to_string();
        if !out.contains(&owned) {
            out.push(owned);
        }
    }
    out
}

pub fn extract_label_candidate(raw: &str, type_name: &str) -> Option<String> {
    let prefix = format!("{type_name}:");
    let rest = raw.strip_prefix(&prefix).unwrap_or(raw).trim();
    if rest.is_empty() {
        return None;
    }
    let label = unquote_label(rest);
    (!label.is_empty()).then(|| label.to_string())
}

fn type_candidates_for(db: &Db, typed: &str) -> Vec<String> {
    filter_type_candidates(&db.panel_candidates(typed.trim()))
}

fn label_candidates_for(db: &Db, type_name: &str, typed: &str) -> Vec<String> {
    let clean_type = type_name.trim().to_ascii_lowercase();
    if clean_type.is_empty() {
        return Vec::new();
    }
    let query = format!("{clean_type}:{}", typed.trim());
    let mut out = Vec::new();
    for raw in db.panel_candidates(&query) {
        if let Some(label) = extract_label_candidate(&raw, &clean_type) {
            if !out.contains(&label) {
                out.push(label);
            }
        }
    }
    out
}

pub fn inline_entry_pixel_width(text_px: i32) -> i32 {
    (text_px + 10).clamp(18, 220)
}

fn sync_entry_width(entry: &gtk::Entry) {
    let text = entry.text();
    let sample = if text.is_empty() { " " } else { text.as_str() };
    let (px_w, _) = entry.create_pango_layout(Some(sample)).pixel_size();
    entry.set_size_request(inline_entry_pixel_width(px_w), -1);
}

#[derive(Clone)]
pub struct TagInlineEditor {
    pub root: gtk::Box,
    pub old_tag: TypedTag,
    pub origin: Origin,
    fixed_type: String,
    type_entry: Option<gtk::Entry>,
    label_entry: gtk::Entry,
    active_part: Rc<Cell<EditPart>>,
    closed: Rc<Cell<bool>>,
    on_finish: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    ctx: Ctx,
}

impl TagInlineEditor {
    pub fn new(
        ctx: &Ctx,
        old_tag: TypedTag,
        origin: Origin,
        on_finish: Rc<dyn Fn()>,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        root.set_widget_name("tag-inline-editor");
        root.add_css_class("tag-inline-editor");
        root.set_valign(gtk::Align::Center);

        let fixed_type = old_tag.tag_type().to_string();
        let changeable = can_change_tag_type(&old_tag.tag_type());
        let type_entry = if changeable {
            let entry = gtk::Entry::new();
            entry.set_widget_name("tag-edit-type-entry");
            entry.add_css_class("tag-inline-type");
            entry.set_width_chars(1);
            entry.set_max_width_chars(1);
            entry.set_text(&fixed_type);
            sync_entry_width(&entry);
            root.append(&entry);
            Some(entry)
        } else {
            let lbl = gtk::Label::new(Some(&fixed_type));
            lbl.set_widget_name("tag-edit-type-fixed");
            lbl.add_css_class("tag-inline-type-fixed");
            root.append(&lbl);
            None
        };

        let sep = gtk::Label::new(Some(":"));
        sep.add_css_class("tag-inline-sep");
        root.append(&sep);

        let label_text = old_tag.label.as_str();
        let label_entry = gtk::Entry::new();
        label_entry.set_widget_name("tag-edit-label-entry");
        label_entry.add_css_class("tag-inline-label");
        label_entry.set_width_chars(1);
        label_entry.set_max_width_chars(1);
        label_entry.set_text(&label_text);
        sync_entry_width(&label_entry);
        root.append(&label_entry);

        let editor = Self {
            root,
            old_tag,
            origin,
            fixed_type,
            type_entry,
            label_entry,
            active_part: Rc::new(Cell::new(EditPart::Label)),
            closed: Rc::new(Cell::new(false)),
            on_finish: Rc::new(RefCell::new(Some(on_finish))),
            ctx: ctx.clone(),
        };
        editor.wire();
        editor
    }

    pub fn focus_initial(&self) {
        self.focus_label();
        let ed = self.clone();
        glib::idle_add_local_once(move || {
            if !ed.closed.get()
                && ed.active_part.get() == EditPart::Label
                && !focused_within(&ed.label_entry)
            {
                ed.label_entry.grab_focus();
                ed.label_entry.select_region(0, -1);
            }
        });
    }

    pub fn current_type(&self) -> String {
        match &self.type_entry {
            Some(entry) => entry.text().to_string(),
            None => self.fixed_type.clone(),
        }
    }

    pub fn current_label(&self) -> String {
        self.label_entry.text().to_string()
    }

    pub fn cancel(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.ctx.panel.set_inline_cancel(None);
        self.ctx.panel.close();
        if let Some(cb) = self.on_finish.borrow_mut().take() {
            cb();
        }
    }

    pub fn commit(&self) {
        if self.closed.get() {
            return;
        }
        let next = match build_replace_new_tag(
            &self.current_type(),
            &self.current_label(),
        ) {
            Ok(tag) => tag,
            Err(err) => {
                self.ctx.tx.emit(Msg::TagEditError(err.to_string()));
                return;
            }
        };
        let old = self.old_tag.clone();
        let origin = self.origin;
        self.cancel();
        if next != old {
            self.ctx.tx.emit(Msg::CommitEditTag {
                old,
                new: next,
                origin,
            });
        }
    }

    pub fn focus_type(&self) {
        let Some(entry) = &self.type_entry else {
            return;
        };
        self.active_part.set(EditPart::Type);
        entry.grab_focus();
        entry.select_region(0, -1);
        self.show_candidates(EditPart::Type, "");
    }

    pub fn focus_label(&self) {
        self.active_part.set(EditPart::Label);
        self.label_entry.grab_focus();
        self.label_entry.select_region(0, -1);
        self.show_candidates(EditPart::Label, "");
    }

    fn show_candidates(&self, part: EditPart, typed: &str) {
        if self.closed.get() {
            return;
        }
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        match part {
            EditPart::Type => self.fill_type_candidates(&list, typed),
            EditPart::Label => self.fill_label_candidates(&list, typed),
        }
        let scroller = scrolled(&list, false);
        scroller.set_size_request(220, 150);
        self.ctx.panel.open_inline_candidates(&self.root, &scroller);
    }

    fn fill_type_candidates(&self, list: &gtk::Box, typed: &str) {
        clear(list);
        let values = type_candidates_for(&self.ctx.db, typed);
        if values.is_empty() {
            list.append(&gtk::Label::new(Some("候補なし")));
            return;
        }
        for name in values {
            let btn = gtk::Button::with_label(&format!("{name}:"));
            let ed = self.clone();
            btn.connect_clicked(move |_| {
                if let Some(entry) = &ed.type_entry {
                    entry.set_text(&name);
                }
                ed.focus_label();
            });
            list.append(&btn);
        }
    }

    fn fill_label_candidates(&self, list: &gtk::Box, typed: &str) {
        clear(list);
        let values =
            label_candidates_for(&self.ctx.db, &self.current_type(), typed);
        if values.is_empty() {
            list.append(&gtk::Label::new(Some("候補なし")));
            return;
        }
        for label in values {
            let btn = gtk::Button::with_label(&label);
            let ed = self.clone();
            btn.connect_clicked(move |_| {
                ed.label_entry.set_text(&label);
                ed.commit();
            });
            list.append(&btn);
        }
    }

    fn wire(&self) {
        let cancel_ed = self.clone();
        self.ctx.panel.set_inline_cancel(Some(Rc::new(move || {
            cancel_ed.cancel();
        })));

        self.wire_label_entry();
        self.wire_type_entry();
    }

    fn wire_label_entry(&self) {
        let ed_change = self.clone();
        self.label_entry.connect_changed(move |entry| {
            sync_entry_width(entry);
            if ed_change.active_part.get() == EditPart::Label {
                ed_change.show_candidates(EditPart::Label, &entry.text());
            }
        });

        let ed_focus = self.clone();
        let focus_ctrl = gtk::EventControllerFocus::new();
        focus_ctrl.connect_enter(move |_| {
            if ed_focus.active_part.get() != EditPart::Label {
                ed_focus.active_part.set(EditPart::Label);
                ed_focus.show_candidates(EditPart::Label, "");
            }
        });
        self.label_entry.add_controller(focus_ctrl);

        let ed_act = self.clone();
        self.label_entry.connect_activate(move |_| {
            ed_act.commit();
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ed_keys = self.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            if key == gdk::Key::Escape {
                ed_keys.cancel();
                return glib::Propagation::Stop;
            }
            if is_shift_tab_key(key, state) && ed_keys.type_entry.is_some() {
                ed_keys.focus_type();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.label_entry.add_controller(keys);
    }

    fn wire_type_entry(&self) {
        let Some(entry) = &self.type_entry else {
            return;
        };

        let ed_click = self.clone();
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            ed_click.focus_type();
        });
        entry.add_controller(click);

        let ed_focus = self.clone();
        let focus_ctrl = gtk::EventControllerFocus::new();
        focus_ctrl.connect_enter(move |_| {
            if ed_focus.active_part.get() != EditPart::Type {
                ed_focus.active_part.set(EditPart::Type);
                ed_focus.show_candidates(EditPart::Type, "");
            }
        });
        entry.add_controller(focus_ctrl);

        let ed_change = self.clone();
        entry.connect_changed(move |e| {
            sync_entry_width(e);
            if ed_change.active_part.get() == EditPart::Type {
                ed_change.show_candidates(EditPart::Type, &e.text());
            }
        });

        let ed_act = self.clone();
        entry.connect_activate(move |_| {
            ed_act.commit();
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ed_keys = self.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            if key == gdk::Key::Escape {
                ed_keys.cancel();
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::Tab
                && !state.contains(gdk::ModifierType::SHIFT_MASK)
            {
                ed_keys.focus_label();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        entry.add_controller(keys);
    }
}

#[cfg(test)]
mod tests {
    use relm4::gtk::gdk;

    use super::{
        extract_label_candidate, filter_type_candidates,
        inline_entry_pixel_width, is_shift_tab_key,
    };

    #[test]
    fn shift_tab_detection_handles_iso_left_tab_and_shifted_tab() {
        assert!(is_shift_tab_key(
            gdk::Key::ISO_Left_Tab,
            gdk::ModifierType::empty()
        ));
        assert!(is_shift_tab_key(
            gdk::Key::ISO_Left_Tab,
            gdk::ModifierType::SHIFT_MASK
        ));
        assert!(is_shift_tab_key(
            gdk::Key::Tab,
            gdk::ModifierType::SHIFT_MASK
        ));
        assert!(!is_shift_tab_key(gdk::Key::Tab, gdk::ModifierType::empty()));
    }

    #[test]
    fn type_candidate_filtering_excludes_non_replaceable_and_tags() {
        let raw = vec![
            "project:".to_string(),
            "status:".to_string(),
            "status:todo".to_string(),
            "size:".to_string(),
            "item_id:".to_string(),
            "itemfile:".to_string(),
            "name:".to_string(),
            "project:".to_string(),
        ];
        assert_eq!(
            filter_type_candidates(&raw),
            vec!["project", "status", "name"]
        );
    }

    #[test]
    fn label_candidate_extraction_strips_prefix_and_quotes() {
        assert_eq!(
            extract_label_candidate("status:todo", "status").as_deref(),
            Some("todo")
        );
        assert_eq!(
            extract_label_candidate("project:\"two words\"", "project")
                .as_deref(),
            Some("two words")
        );
        assert_eq!(extract_label_candidate("status:", "status"), None);
    }

    #[test]
    fn inline_entry_pixel_width_clamps_to_text_bounds() {
        assert_eq!(inline_entry_pixel_width(0), 18);
        assert_eq!(inline_entry_pixel_width(40), 50);
        assert_eq!(inline_entry_pixel_width(300), 220);
    }
}
