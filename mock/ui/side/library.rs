use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::TypedTag;

use super::super::dnd::{self, Origin, Payload, Zone};
use super::super::wrap_box::WrapBox;
use super::super::{on_click, set_class, tag_menu, type_menu, Tx};
use super::listing::{Listing, ListingKey};
use super::selection::{
    selectable_tag_chip, tag_chip_label, ChipEntry, TagChipSpec, TypeChipEntry,
};
use super::{replaced, tag_chip_classes, Side, SideAddKind, TagList};
use crate::app::Msg;
use crate::model::db::{TypeEntry, TAG_PAGE};
use crate::model::query::QueryFunc;
use crate::model::side_mode::{
    can_attach_wanted, filter_heading_text, type_chip_text, ClickMods,
};
use crate::model::tags::{
    can_delete_library_tag, definable_tag, definable_type, format_tag_display,
    format_tag_label,
};

fn apply_trash_drag_state(
    btn: &gtk::Button,
    forbidden: &gtk::Image,
    payload: Option<&Payload>,
    focused: bool,
) {
    let accepted =
        payload.map(|p| dnd::can_accept_drop(p, &Zone::Trash, focused));
    set_class(btn, "trash-drop-ready", accepted == Some(true));
    set_class(btn, "trash-drop-forbidden", accepted == Some(false));
    forbidden.set_visible(accepted == Some(false));
}

pub(super) fn build_trash_button(tx: &Tx) -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_widget_name("side-trash-button");
    btn.add_css_class("side-trash-button");
    btn.set_valign(gtk::Align::Center);
    btn.set_tooltip_text(Some("ゴミ箱 (D&Dで削除 / クリックで選択削除)"));

    let icon = gtk::Image::from_icon_name("user-trash-symbolic");
    icon.set_widget_name("trash-base-icon");
    icon.add_css_class("trash-base-icon");
    icon.set_pixel_size(16);

    let forbidden = gtk::Image::from_icon_name("action-unavailable-symbolic");
    forbidden.set_widget_name("trash-forbidden-icon");
    forbidden.add_css_class("trash-forbidden-icon");
    forbidden.set_pixel_size(22);
    forbidden.set_halign(gtk::Align::Center);
    forbidden.set_valign(gtk::Align::Center);
    forbidden.set_can_target(false);
    forbidden.set_visible(false);

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&icon));
    overlay.add_overlay(&forbidden);
    overlay.set_measure_overlay(&forbidden, false);
    btn.set_child(Some(&overlay));

    on_click(&btn, tx, Msg::ToggleTrash);
    dnd::drop_target(&btn, tx, || Zone::Trash);

    let weak_btn = btn.downgrade();
    let weak_forbidden = forbidden.downgrade();
    dnd::on_active_drag_changed(move |payload| {
        let (Some(b), Some(f)) = (weak_btn.upgrade(), weak_forbidden.upgrade())
        else {
            return false;
        };
        apply_trash_drag_state(&b, &f, payload, dnd::is_focus_active());
        true
    });

    btn
}

pub(super) struct AddButton {
    pub(super) button: gtk::Button,
    wanted: Rc<RefCell<String>>,
    shown: RefCell<(String, u64)>,
}

impl AddButton {
    pub(super) fn new(
        widget_name: &str,
        tooltip: &str,
        kind: SideAddKind,
        tx: &Tx,
    ) -> Self {
        let button = gtk::Button::new();
        button.set_widget_name(widget_name);
        button.add_css_class("tag-chip");
        button.set_halign(gtk::Align::Start);
        button.set_tooltip_text(Some(tooltip));
        button.set_visible(false);
        let wanted = Rc::new(RefCell::new(String::new()));
        let (adding, text_ref) = (tx.clone(), wanted.clone());
        button.connect_clicked(move |_| {
            let text = text_ref.borrow().clone();
            adding.emit(Msg::SideAdd(kind, text));
        });
        Self {
            button,
            wanted,
            shown: RefCell::new((String::new(), u64::MAX)),
        }
    }

    pub(super) fn set_state(&self, text: &str, visible: bool) {
        self.button.set_visible(visible);
        self.button.set_label(&format!("+ ({text})"));
        *self.wanted.borrow_mut() = text.to_string();
    }

    pub(super) fn update(
        &self,
        text: &str,
        epoch: u64,
        show: impl FnOnce(&str) -> bool,
    ) {
        let key = (text.to_string(), epoch);
        if replaced(&self.shown, key) {
            self.set_state(text, show(text));
        }
    }
}

impl Side {
    pub(super) fn sync_filter_frames(&self) {
        let raw = self.finder.raw_text();
        let heading = filter_heading_text(&raw, &self.finder.filter());
        set_class(&self.filter_box, "filter-results-frame", heading.is_some());
        self.filter_heading.set_visible(heading.is_some());
        if let Some(text) = heading {
            self.filter_heading.set_text(&text);
        }
    }

    pub(super) fn show_create_buttons(
        &self,
        attached: &[(TypedTag, usize)],
        targets: usize,
        epoch: u64,
    ) {
        if self.modes.is_preview_readonly() {
            self.create_attach.set_state("", false);
            self.create_tag.update("", epoch, |_| false);
            self.create_type.update("", epoch, |_| false);
            return;
        }
        let raw = self.finder.raw_text();
        if !self.modes.is_type_mode() {
            let wanted_tag = if raw.contains(':') { raw.as_str() } else { "" };
            let can_attach = can_attach_wanted(wanted_tag, attached, targets);
            self.create_attach.set_state(wanted_tag, can_attach);
            self.create_tag.update(wanted_tag, epoch, |text| {
                definable_tag(text)
                    .is_ok_and(|tag| !self.ctx.db.knows_tag(&tag))
            });
            self.create_type.update("", epoch, |_| false);
        } else {
            self.create_attach.set_state("", false);
            self.create_tag.update("", epoch, |_| false);
            let wanted_type = match raw.split_once(':') {
                Some((k, l)) if l.trim().is_empty() => k.trim(),
                Some(_) => "",
                None => raw.trim(),
            };
            self.create_type.update(wanted_type, epoch, |text| {
                definable_type(text)
                    .is_ok_and(|kind| !self.ctx.db.knows_type(&kind))
            });
        }
    }

    fn library_chip(&self, list: &Listing, tag: &TypedTag) {
        let removable = can_delete_library_tag(tag);
        let (base_class, unremovable) = tag_chip_classes(tag, removable);
        let prefix = format!("{}:", tag.tag_type());
        let label_text = format_tag_label(tag);
        let text = format_tag_display(tag);
        let shown_text = self.modes.effective_func().display_chip(&text);
        let known = selectable_tag_chip(
            TagChipSpec {
                prefix: Some(&prefix),
                label_text: &label_text,
                suffix: None,
                full_display: &shown_text,
                tooltip: &shown_text,
                base_class,
                tag,
                origin: Origin::Library,
            },
            &self.tag_ctrl,
            &self.attached_keys,
        );
        let root = &known.root;
        set_class(root, "tag-chip-unremovable", unremovable);
        let zone = Zone::Chip(tag.clone(), Origin::Library);
        dnd::drop_target(root, &self.ctx.tx, move || zone.clone());
        tag_menu(root, &self.ctx, tag.clone(), Origin::Library, false);
        list.flow.append(root);
        list.chips.borrow_mut().push(ChipEntry {
            tag: tag.clone(),
            compact: known,
            base_class,
            base_display: text.clone(),
            base_tooltip: text,
        });
    }

    pub(super) fn type_chip(
        &self,
        flow: &WrapBox,
        entry: &TypeEntry,
    ) -> TypeChipEntry {
        let tag_type = &entry.tag_type;
        let base_text = type_chip_text(tag_type);
        let text = self.modes.effective_func().display_chip(&base_text);
        let label = tag_chip_label(&text, "tag-chip");
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
        let (captured, sel_press, tx_press, kind_press, modes_press) = (
            mods.clone(),
            Rc::downgrade(&self.type_ctrl.selection),
            self.ctx.tx.clone(),
            tag_type.clone(),
            self.modes.downgrade(),
        );
        click.connect_pressed(move |gesture, _, _, _| {
            captured.set(gesture.current_event_state());
            let (Some(modes_p), Some(sel_p)) =
                (modes_press.upgrade(), sel_press.upgrade())
            else {
                return;
            };
            if modes_p.is_preview_readonly() {
                return;
            }
            let targets = sel_p.borrow().drag_targets(&kind_press);
            tx_press.emit(Msg::StageTempTypes(targets));
        });
        let (ctrl_rel, kind_rel) =
            (Rc::downgrade(&self.type_ctrl), tag_type.clone());
        click.connect_released(move |_, _, _, _| {
            if let Some(ctrl_rel) = ctrl_rel.upgrade() {
                ctrl_rel.handle_chip_click(
                    kind_rel.clone(),
                    ClickMods::from_state(mods.get()),
                );
            }
        });
        label.add_controller(click);
        type_menu(&label, &self.ctx, tag_type.clone());
        let (sel_drag, kind_drag, modes_drag) = (
            Rc::downgrade(&self.type_ctrl.selection),
            tag_type.clone(),
            self.modes.downgrade(),
        );
        dnd::drag_source(&label, move |_| {
            let (Some(sel_d), Some(modes_d)) =
                (sel_drag.upgrade(), modes_drag.upgrade())
            else {
                return None;
            };
            let targets = sel_d.borrow().drag_targets(&kind_drag);
            let func = modes_d.effective_func();
            if func != QueryFunc::Id {
                let joined = targets
                    .iter()
                    .map(|t| format!("{t}:"))
                    .collect::<Vec<_>>()
                    .join(" | ");
                let expr = func.apply(&joined);
                let badge = func.display_chip(&joined);
                return Some((
                    badge,
                    dnd::provider(Payload::Operand(expr), &[]),
                ));
            }
            let (badge, payload) = match targets.as_slice() {
                [one] => (
                    format!("{one}:"),
                    Payload::Type(one.clone(), Origin::Library),
                ),
                many => (
                    format!("{} 件の Type", many.len()),
                    Payload::Types(many.to_vec(), Origin::Library),
                ),
            };
            Some((badge, dnd::provider(payload, &[])))
        });
        flow.append(&label);
        TypeChipEntry {
            tag_type: tag_type.clone(),
            match_kind: entry.match_kind,
            widget: label,
        }
    }

    fn load_tags(&self, list: &Listing, system: bool) {
        let filter = self.finder.filter();
        let seed = self.modes.random_seed();
        let excluded = self.attached_keys.borrow();
        let mut added = 0usize;
        while added < TAG_PAGE {
            let Some(from) = list.cursor() else {
                return;
            };
            let page = if system {
                self.ctx.db.system_tag_page_with_seed(&filter, from, seed)
            } else {
                self.ctx.db.user_tag_page_with_seed(&filter, from, seed)
            };
            for tag in page.entries.iter().filter(|t| !excluded.contains(t)) {
                self.library_chip(list, tag);
                added += 1;
            }
            list.loaded(page.next);
            if page.next.is_none() {
                break;
            }
        }
    }

    fn load_types(&self, list: &Listing, system: bool) {
        let filter = self.finder.filter();
        let seed = self.modes.random_seed();
        let excluded = self.attached_type_keys.borrow();
        let mut added = 0usize;
        while added < TAG_PAGE {
            let Some(from) = list.cursor() else {
                return;
            };
            let page = self
                .ctx
                .db
                .type_entry_page_with_seed(!system, &filter, from, seed);
            let page_len = page.entries.len();
            for entry in page
                .entries
                .iter()
                .filter(|e| !excluded.contains(&e.tag_type))
            {
                let chip = self.type_chip(&list.flow, entry);
                list.type_chips.borrow_mut().push(chip);
                added += 1;
            }
            list.loaded(page.next);
            if page.next.is_none() || page_len < TAG_PAGE {
                break;
            }
        }
    }

    fn key(&self) -> ListingKey {
        (
            self.epoch.get(),
            self.modes.is_type_mode(),
            self.finder.filter(),
            self.modes.random_seed(),
        )
    }

    fn fresh(&self, list: &Listing) -> bool {
        let key = self.key();
        let stale = list.is_stale(&key);
        if stale {
            list.renew(key);
        }
        stale
    }

    pub(super) fn rebuild_tag_chips(&self) {
        let mut all = self.tag_ctrl.chips.borrow_mut();
        all.clear();
        all.extend(self.attached_chips.borrow().iter().cloned());
        all.extend(self.tags.chips.borrow().iter().cloned());
        all.extend(self.system.chips.borrow().iter().cloned());
    }

    pub(super) fn rebuild_type_chips(&self) {
        let mut all = self.type_ctrl.chips.borrow_mut();
        all.clear();
        all.extend(self.attached_type_chips.borrow().iter().cloned());
        all.extend(self.tags.type_chips.borrow().iter().cloned());
        all.extend(self.system.type_chips.borrow().iter().cloned());
    }

    pub(super) fn show_lists(&self) {
        let type_mode = self.modes.is_type_mode();
        let mut rebuilt = false;
        if self.fresh(&self.tags) {
            self.cancel_inline_edit();
            rebuilt = true;
            if type_mode {
                self.load_types(&self.tags, false);
            } else {
                self.load_tags(&self.tags, false);
            }
        }
        let open = self.system_section.is_expanded();
        if open && self.fresh(&self.system) {
            self.cancel_inline_edit();
            rebuilt = true;
            if type_mode {
                self.load_types(&self.system, true);
            } else {
                self.load_tags(&self.system, true);
            }
        }
        if type_mode {
            if rebuilt {
                self.rebuild_type_chips();
                self.type_ctrl.retain_visible();
            } else {
                self.type_ctrl.sync_styles();
            }
        } else if rebuilt {
            self.rebuild_tag_chips();
            self.tag_ctrl.retain_visible();
            self.sync_tag_compaction();
        } else {
            self.tag_ctrl.sync_styles();
        }
    }

    pub fn load_more(&self, list: TagList) {
        let system_open = self.system_section.is_expanded();
        let type_mode = self.modes.is_type_mode();
        let mut loaded = false;
        match list {
            TagList::User => {
                if type_mode {
                    self.load_types(&self.tags, false);
                } else {
                    self.load_tags(&self.tags, false);
                }
                loaded = true;
            }
            TagList::System => {
                if type_mode {
                    self.load_types(&self.system, true);
                } else {
                    self.load_tags(&self.system, true);
                }
                loaded = true;
            }
            TagList::Bottom if self.tags.cursor().is_some() => {
                if type_mode {
                    self.load_types(&self.tags, false);
                } else {
                    self.load_tags(&self.tags, false);
                }
                loaded = true;
            }
            TagList::Bottom if system_open => {
                if type_mode {
                    self.load_types(&self.system, true);
                } else {
                    self.load_tags(&self.system, true);
                }
                loaded = true;
            }
            TagList::SystemOpened => self.show_lists(),
            TagList::Bottom => {}
        }
        if loaded {
            if type_mode {
                self.rebuild_type_chips();
                self.type_ctrl.retain_visible();
            } else {
                self.rebuild_tag_chips();
                self.tag_ctrl.sync_styles();
                self.sync_tag_compaction();
            }
        }
    }
}
