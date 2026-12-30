use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use crate::app::Msg;
use crate::domain::identicon::unquote_label;
use crate::domain::tags::{
    build_replace_new_tag, can_change_tag_type, can_replace_tag,
    validate_custom_type_name,
};
use crate::domain::QueryCompleter;
use crate::kit::dnd::Origin;
use crate::kit::{clear, focused_within, scrolled, UiShell};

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

fn type_candidates_for(
    completer: &dyn QueryCompleter,
    typed: &str,
) -> Vec<String> {
    filter_type_candidates(&completer.panel_candidates(typed.trim()))
}

fn label_candidates_for(
    completer: &dyn QueryCompleter,
    type_name: &str,
    typed: &str,
) -> Vec<String> {
    let clean_type = type_name.trim().to_ascii_lowercase();
    if clean_type.is_empty() {
        return Vec::new();
    }
    let query = format!("{clean_type}:{}", typed.trim());
    let mut out = Vec::new();
    for raw in completer.panel_candidates(&query) {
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

struct TagEditorInner {
    root: glib::WeakRef<gtk::Box>,
    old_tag: TypedTag,
    origin: Origin,
    fixed_type: String,
    type_entry: Option<glib::WeakRef<gtk::Entry>>,
    label_entry: glib::WeakRef<gtk::Entry>,
    active_part: Cell<EditPart>,
    closed: Cell<bool>,
    on_finish: RefCell<Option<Rc<dyn Fn()>>>,
    shell: UiShell,
    completer: Rc<dyn QueryCompleter>,
}

#[derive(Clone)]
pub struct TagInlineEditor {
    pub root: gtk::Box,
    inner: Rc<TagEditorInner>,
}

impl TagEditorInner {
    fn current_type(&self) -> String {
        self.type_entry
            .as_ref()
            .and_then(|e| e.upgrade())
            .map(|entry| entry.text().to_string())
            .unwrap_or_else(|| self.fixed_type.clone())
    }

    fn current_label(&self) -> String {
        self.label_entry
            .upgrade()
            .map(|entry| entry.text().to_string())
            .unwrap_or_default()
    }

    fn cancel(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.shell.panel.set_inline_cancel(None);
        self.shell.panel.close();
        if let Some(cb) = self.on_finish.borrow_mut().take() {
            cb();
        }
    }

    fn commit(&self) {
        if self.closed.get() {
            return;
        }
        let next = match build_replace_new_tag(
            &self.current_type(),
            &self.current_label(),
        ) {
            Ok(tag) => tag,
            Err(err) => {
                self.shell.tx.emit(Msg::TagEditError(err.to_string()));
                return;
            }
        };
        let old = self.old_tag.clone();
        let origin = self.origin;
        self.cancel();
        if next != old {
            self.shell.tx.emit(Msg::CommitEditTag {
                old,
                new: next,
                origin,
            });
        }
    }

    fn focus_type(self: &Rc<Self>) {
        let Some(entry) = self.type_entry.as_ref().and_then(|e| e.upgrade())
        else {
            return;
        };
        self.active_part.set(EditPart::Type);
        entry.grab_focus();
        entry.select_region(0, -1);
        self.show_candidates(EditPart::Type, "");
    }

    fn focus_label(self: &Rc<Self>) {
        let Some(label_entry) = self.label_entry.upgrade() else {
            return;
        };
        self.active_part.set(EditPart::Label);
        label_entry.grab_focus();
        label_entry.select_region(0, -1);
        self.show_candidates(EditPart::Label, "");
    }

    fn show_candidates(self: &Rc<Self>, part: EditPart, typed: &str) {
        if self.closed.get() {
            return;
        }
        let Some(root) = self.root.upgrade() else {
            return;
        };
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        match part {
            EditPart::Type => self.fill_type_candidates(&list, typed),
            EditPart::Label => self.fill_label_candidates(&list, typed),
        }
        let scroller = scrolled(&list, false);
        scroller.set_size_request(220, 150);
        self.shell.panel.open_inline_candidates(&root, &scroller);
    }

    fn fill_type_candidates(self: &Rc<Self>, list: &gtk::Box, typed: &str) {
        clear(list);
        let values = type_candidates_for(self.completer.as_ref(), typed);
        if values.is_empty() {
            list.append(&gtk::Label::new(Some("候補なし")));
            return;
        }
        for name in values {
            let btn = gtk::Button::with_label(&format!("{name}:"));
            let ed = self.clone();
            btn.connect_clicked(move |_| {
                if let Some(entry) =
                    ed.type_entry.as_ref().and_then(|e| e.upgrade())
                {
                    entry.set_text(&name);
                }
                ed.focus_label();
            });
            list.append(&btn);
        }
    }

    fn fill_label_candidates(self: &Rc<Self>, list: &gtk::Box, typed: &str) {
        clear(list);
        let values = label_candidates_for(
            self.completer.as_ref(),
            &self.current_type(),
            typed,
        );
        if values.is_empty() {
            list.append(&gtk::Label::new(Some("候補なし")));
            return;
        }
        for label in values {
            let btn = gtk::Button::with_label(&label);
            let ed = self.clone();
            btn.connect_clicked(move |_| {
                if let Some(entry) = ed.label_entry.upgrade() {
                    entry.set_text(&label);
                }
                ed.commit();
            });
            list.append(&btn);
        }
    }
}

impl TagInlineEditor {
    pub fn new(
        shell: &UiShell,
        completer: Rc<dyn QueryCompleter>,
        old_tag: TypedTag,
        origin: Origin,
        label_only: bool,
        on_finish: Rc<dyn Fn()>,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        root.set_widget_name("tag-inline-editor");
        root.add_css_class("tag-inline-editor");
        root.set_valign(gtk::Align::Center);

        let fixed_type = old_tag.tag_type().to_string();
        let type_entry = if label_only {
            None
        } else {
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
            type_entry
        };

        let label_text = old_tag.label.as_str();
        let label_entry = gtk::Entry::new();
        label_entry.set_widget_name("tag-edit-label-entry");
        label_entry.add_css_class("tag-inline-label");
        label_entry.set_width_chars(1);
        label_entry.set_max_width_chars(1);
        label_entry.set_text(&label_text);
        sync_entry_width(&label_entry);
        root.append(&label_entry);

        let inner = Rc::new(TagEditorInner {
            root: root.downgrade(),
            old_tag,
            origin,
            fixed_type,
            type_entry: type_entry.as_ref().map(|e| e.downgrade()),
            label_entry: label_entry.downgrade(),
            active_part: Cell::new(EditPart::Label),
            closed: Cell::new(false),
            on_finish: RefCell::new(Some(on_finish)),
            shell: shell.clone(),
            completer,
        });
        let editor = Self { root, inner };
        editor.wire(type_entry.as_ref(), &label_entry);
        editor
    }

    pub fn focus_initial(&self) {
        self.focus_label();
        let ed = self.inner.clone();
        glib::idle_add_local_once(move || {
            let Some(label_entry) = ed.label_entry.upgrade() else {
                return;
            };
            if !ed.closed.get()
                && ed.active_part.get() == EditPart::Label
                && !focused_within(&label_entry)
            {
                label_entry.grab_focus();
                label_entry.select_region(0, -1);
            }
        });
    }

    pub fn cancel(&self) {
        self.inner.cancel();
    }

    pub fn focus_label(&self) {
        self.inner.focus_label();
    }

    fn wire(&self, type_entry: Option<&gtk::Entry>, label_entry: &gtk::Entry) {
        let cancel_ed = Rc::downgrade(&self.inner);
        self.inner
            .shell
            .panel
            .set_inline_cancel(Some(Rc::new(move || {
                if let Some(ed) = cancel_ed.upgrade() {
                    ed.cancel();
                }
            })));

        self.wire_label_entry(label_entry);
        if let Some(entry) = type_entry {
            self.wire_type_entry(entry);
        }
    }

    fn wire_label_entry(&self, label_entry: &gtk::Entry) {
        let ed_change = self.inner.clone();
        label_entry.connect_changed(move |entry| {
            sync_entry_width(entry);
            if ed_change.active_part.get() == EditPart::Label {
                ed_change.show_candidates(EditPart::Label, &entry.text());
            }
        });

        let ed_focus = self.inner.clone();
        let focus_ctrl = gtk::EventControllerFocus::new();
        focus_ctrl.connect_enter(move |_| {
            if ed_focus.active_part.get() != EditPart::Label {
                ed_focus.active_part.set(EditPart::Label);
                ed_focus.show_candidates(EditPart::Label, "");
            }
        });
        label_entry.add_controller(focus_ctrl);

        let ed_act = self.inner.clone();
        label_entry.connect_activate(move |_| {
            ed_act.commit();
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ed_keys = self.inner.clone();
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
        label_entry.add_controller(keys);
    }

    fn wire_type_entry(&self, entry: &gtk::Entry) {
        let ed_click = self.inner.clone();
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            ed_click.focus_type();
        });
        entry.add_controller(click);

        let ed_focus = self.inner.clone();
        let focus_ctrl = gtk::EventControllerFocus::new();
        focus_ctrl.connect_enter(move |_| {
            if ed_focus.active_part.get() != EditPart::Type {
                ed_focus.active_part.set(EditPart::Type);
                ed_focus.show_candidates(EditPart::Type, "");
            }
        });
        entry.add_controller(focus_ctrl);

        let ed_change = self.inner.clone();
        entry.connect_changed(move |e| {
            sync_entry_width(e);
            if ed_change.active_part.get() == EditPart::Type {
                ed_change.show_candidates(EditPart::Type, &e.text());
            }
        });

        let ed_act = self.inner.clone();
        entry.connect_activate(move |_| {
            ed_act.commit();
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ed_keys = self.inner.clone();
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

struct TypeEditorInner {
    root: glib::WeakRef<gtk::Box>,
    old_type: TagType,
    entry: glib::WeakRef<gtk::Entry>,
    closed: Cell<bool>,
    on_finish: RefCell<Option<Rc<dyn Fn()>>>,
    shell: UiShell,
    completer: Rc<dyn QueryCompleter>,
}

#[derive(Clone)]
pub struct TypeInlineEditor {
    pub root: gtk::Box,
    inner: Rc<TypeEditorInner>,
}

impl TypeEditorInner {
    fn cancel(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.shell.panel.set_inline_cancel(None);
        self.shell.panel.close();
        if let Some(cb) = self.on_finish.borrow_mut().take() {
            cb();
        }
    }

    fn commit(&self) {
        if self.closed.get() {
            return;
        }
        let raw = self
            .entry
            .upgrade()
            .map(|e| e.text().to_string())
            .unwrap_or_default();
        let name = raw.trim().to_ascii_lowercase();
        if name.is_empty() {
            self.shell
                .tx
                .emit(Msg::TagEditError("Type 名を入力してください".into()));
            return;
        }
        let next = TagType::from(name.as_str());
        if matches!(next, TagType::Custom(_)) {
            if let Err(err) = validate_custom_type_name(&name) {
                self.shell.tx.emit(Msg::TagEditError(err.to_string()));
                return;
            }
        }
        if !can_replace_tag(&next) {
            self.shell.tx.emit(Msg::TagEditError(
                "この Type 名には変更できません".into(),
            ));
            return;
        }
        let old = self.old_type.clone();
        self.cancel();
        if next != old {
            self.shell.tx.emit(Msg::CommitEditType { old, new: next });
        }
    }

    fn show_candidates(self: &Rc<Self>, typed: &str) {
        if self.closed.get() {
            return;
        }
        let Some(root) = self.root.upgrade() else {
            return;
        };
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let values = type_candidates_for(self.completer.as_ref(), typed);
        if values.is_empty() {
            list.append(&gtk::Label::new(Some("候補なし")));
        } else {
            for name in values {
                let btn = gtk::Button::with_label(&format!("{name}:"));
                let ed = self.clone();
                btn.connect_clicked(move |_| {
                    if let Some(entry) = ed.entry.upgrade() {
                        entry.set_text(&name);
                    }
                    ed.commit();
                });
                list.append(&btn);
            }
        }
        let scroller = scrolled(&list, false);
        scroller.set_size_request(220, 150);
        self.shell.panel.open_inline_candidates(&root, &scroller);
    }
}

impl TypeInlineEditor {
    pub fn new(
        shell: &UiShell,
        completer: Rc<dyn QueryCompleter>,
        old_type: TagType,
        on_finish: Rc<dyn Fn()>,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        root.set_widget_name("type-inline-editor");
        root.add_css_class("tag-inline-editor");
        root.set_valign(gtk::Align::Center);

        let entry = gtk::Entry::new();
        entry.set_widget_name("type-edit-entry");
        entry.add_css_class("tag-inline-type");
        entry.set_width_chars(1);
        entry.set_max_width_chars(1);
        entry.set_text(&old_type.to_string());
        sync_entry_width(&entry);
        root.append(&entry);

        let sep = gtk::Label::new(Some(":"));
        sep.add_css_class("tag-inline-sep");
        root.append(&sep);

        let inner = Rc::new(TypeEditorInner {
            root: root.downgrade(),
            old_type,
            entry: entry.downgrade(),
            closed: Cell::new(false),
            on_finish: RefCell::new(Some(on_finish)),
            shell: shell.clone(),
            completer,
        });

        let cancel_ed = Rc::downgrade(&inner);
        inner.shell.panel.set_inline_cancel(Some(Rc::new(move || {
            if let Some(ed) = cancel_ed.upgrade() {
                ed.cancel();
            }
        })));

        let ed_change = inner.clone();
        entry.connect_changed(move |e| {
            sync_entry_width(e);
            ed_change.show_candidates(&e.text());
        });
        let ed_act = inner.clone();
        entry.connect_activate(move |_| {
            ed_act.commit();
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ed_keys = inner.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                ed_keys.cancel();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        entry.add_controller(keys);

        Self { root, inner }
    }

    pub fn focus_initial(&self) {
        if let Some(entry) = self.inner.entry.upgrade() {
            entry.grab_focus();
            entry.select_region(0, -1);
        }
        let ed = self.inner.clone();
        glib::idle_add_local_once(move || {
            let Some(entry) = ed.entry.upgrade() else {
                return;
            };
            if !ed.closed.get() && !focused_within(&entry) {
                entry.grab_focus();
                entry.select_region(0, -1);
            }
        });
    }

    pub fn cancel(&self) {
        self.inner.cancel();
    }
}
