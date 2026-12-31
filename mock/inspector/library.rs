use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::listing::{chip_wrap, sync_wrap_compaction, Listing, ListingKey};
use super::mode_model::{
    can_attach_wanted, filter_heading_text,
    resolve_expanded_types_with_defaults, toggle_type_group_override,
    type_chip_text, ClickMods, SideViewMode, DEFAULT_EXPANDED_TYPE_COUNT,
    GROUP_TAG_INITIAL_LIMIT,
};
use super::modes::SideModeController;
use super::selection::{
    selectable_tag_chip, ChipEntry, TagChipSpec, TagSelectionController,
    TypeChipEntry,
};
use super::{
    replaced, tag_chip_classes, type_chip_classes, Side, SideAddKind, TagList,
};
use crate::app::Msg;
use crate::domain::db::{TagCursor, TypeEntry, TypeMatch, TAG_PAGE};
use crate::domain::tags::{
    can_delete_library_tag, definable_tag, definable_type, format_tag_display,
    format_tag_label,
};
use crate::kit::dnd::{self, Origin, Payload, Zone};
use crate::kit::tag_shape::{TagShape, TagShapeKind};
use crate::kit::wrap_box::WrapBox;
use crate::kit::{
    clear, on_click, set_class, style, tag_menu_with_mode, type_menu, Tx,
    UiShell,
};
use crate::query_bar::QueryFunc;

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
    shape: TagShape,
    kind: SideAddKind,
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
        button.add_css_class("tag-shape-hit");
        button.set_halign(gtk::Align::Start);
        button.set_tooltip_text(Some(tooltip));
        button.set_visible(false);
        let shape_kind = if kind == SideAddKind::CreateType {
            TagShapeKind::Type
        } else {
            TagShapeKind::Tag
        };
        let shape = TagShape::new(shape_kind, 26.0);
        shape.add_css_class("tag-shape-md");
        shape.set_style(style::tag_palette().outline_dashed());
        let plus = gtk::Image::from_icon_name("list-add-symbolic");
        plus.set_pixel_size(12);
        shape.set_head_child(Some(&plus));
        button.set_child(Some(&shape));
        let wanted = Rc::new(RefCell::new(String::new()));
        let (adding, text_ref) = (tx.clone(), wanted.clone());
        button.connect_clicked(move |_| {
            let text = text_ref.borrow().clone();
            adding.emit(Msg::SideAdd(kind, text));
        });
        Self {
            button,
            shape,
            kind,
            wanted,
            shown: RefCell::new((String::new(), u64::MAX)),
        }
    }

    pub(super) fn set_state(&self, text: &str, visible: bool) {
        self.button.set_visible(visible);
        if self.kind == SideAddKind::CreateType {
            let ty = gtk::Label::new(Some(text.trim_end_matches(':')));
            ty.add_css_class("tag-shape-type");
            self.shape.set_single_child(Some(&ty));
        } else if let Some((ty_s, lbl_s)) = text.split_once(':') {
            self.shape.set_kind(TagShapeKind::Tag);
            let ty = gtk::Label::new(Some(ty_s));
            ty.add_css_class("tag-shape-type");
            let lbl = gtk::Label::new(Some(lbl_s));
            lbl.add_css_class("tag-shape-label");
            self.shape.set_type_child(Some(&ty));
            self.shape.set_label_child(Some(&lbl));
        } else {
            self.shape.set_kind(TagShapeKind::Type);
            let ty = gtk::Label::new(Some(text));
            ty.add_css_class("tag-shape-type");
            self.shape.set_single_child(Some(&ty));
        }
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
        match self.modes.view_mode() {
            SideViewMode::Tags => {
                let wanted_tag =
                    if raw.contains(':') { raw.as_str() } else { "" };
                let can_attach =
                    can_attach_wanted(wanted_tag, attached, targets);
                self.create_attach.set_state(wanted_tag, can_attach);
                self.create_tag.update(wanted_tag, epoch, |text| {
                    definable_tag(text)
                        .is_ok_and(|tag| !self.catalog.knows_tag(&tag))
                });
                self.create_type.update("", epoch, |_| false);
            }
            SideViewMode::Types => {
                self.create_attach.set_state("", false);
                self.create_tag.update("", epoch, |_| false);
                let wanted_type = match raw.split_once(':') {
                    Some((k, l)) if l.trim().is_empty() => k.trim(),
                    Some(_) => "",
                    None => raw.trim(),
                };
                self.create_type.update(wanted_type, epoch, |text| {
                    definable_type(text)
                        .is_ok_and(|kind| !self.catalog.knows_type(&kind))
                });
            }
            SideViewMode::Grouped => {
                if raw.contains(':') {
                    let can_attach = can_attach_wanted(&raw, attached, targets);
                    self.create_attach.set_state(&raw, can_attach);
                    self.create_tag.update(&raw, epoch, |text| {
                        definable_tag(text)
                            .is_ok_and(|tag| !self.catalog.knows_tag(&tag))
                    });
                    self.create_type.update("", epoch, |_| false);
                } else {
                    self.create_attach.set_state("", false);
                    self.create_tag.update("", epoch, |_| false);
                    self.create_type.update(raw.trim(), epoch, |text| {
                        definable_type(text)
                            .is_ok_and(|kind| !self.catalog.knows_type(&kind))
                    });
                }
            }
        }
    }

    fn library_chip(&self, list: &Listing, tag: &TypedTag, visible: bool) {
        let entry = build_library_tag_chip(
            &self.shell,
            &self.modes,
            &self.tag_ctrl,
            &self.attached_keys,
            &list.flow,
            tag,
            visible,
            false,
        );
        list.chips.borrow_mut().push(entry);
    }

    pub(super) fn type_chip(
        &self,
        flow: &WrapBox,
        entry: &TypeEntry,
    ) -> TypeChipEntry {
        let tag_type = &entry.tag_type;
        let base_text = type_chip_text(tag_type);
        let func = self.modes.effective_func();
        let text = func.display_chip(&base_text);
        let chip_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        chip_box.add_css_class("tag-chip");
        chip_box.add_css_class("tag-shape-host");
        chip_box.set_tooltip_text(Some(&text));
        let inner_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        inner_slot.set_valign(gtk::Align::Center);
        let shape = TagShape::new(TagShapeKind::Type, 26.0);
        shape.add_css_class("tag-shape-md");
        shape.set_style(style::tag_palette().outline_default());
        let label = gtk::Label::new(Some(tag_type.as_str()));
        label.add_css_class("tag-shape-type");
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(26);
        shape.set_single_child(Some(&label));
        inner_slot.append(&shape);
        chip_box.append(&inner_slot);
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
        let (captured, sel_press, tx_press, kind_press, modes_press, box_press) = (
            mods.clone(),
            Rc::downgrade(&self.type_ctrl.selection),
            self.shell.tx.clone(),
            tag_type.clone(),
            self.modes.downgrade(),
            chip_box.downgrade(),
        );
        click.connect_pressed(move |gesture, _, _, _| {
            if box_press
                .upgrade()
                .is_some_and(|w| w.has_css_class("tag-chip-editing"))
            {
                return;
            }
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
        let (ctrl_rel, kind_rel, box_rel) = (
            Rc::downgrade(&self.type_ctrl),
            tag_type.clone(),
            chip_box.downgrade(),
        );
        click.connect_released(move |_, _, _, _| {
            if box_rel
                .upgrade()
                .is_some_and(|w| w.has_css_class("tag-chip-editing"))
            {
                return;
            }
            if let Some(ctrl_rel) = ctrl_rel.upgrade() {
                ctrl_rel.handle_chip_click(
                    kind_rel.clone(),
                    ClickMods::from_state(mods.get()),
                );
            }
        });
        chip_box.add_controller(click);
        type_menu(&chip_box, &self.shell, tag_type.clone());
        let (sel_drag, kind_drag, modes_drag, box_drag) = (
            Rc::downgrade(&self.type_ctrl.selection),
            tag_type.clone(),
            self.modes.downgrade(),
            chip_box.downgrade(),
        );
        dnd::drag_source(&chip_box, move |_| {
            if box_drag
                .upgrade()
                .is_some_and(|w| w.has_css_class("tag-chip-editing"))
            {
                return None;
            }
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
        flow.append(&chip_box);
        let entry = TypeChipEntry {
            tag_type: tag_type.clone(),
            match_kind: entry.match_kind,
            widget: chip_box,
            inner_slot,
            shape,
            label,
            func_state: Rc::new(Cell::new(QueryFunc::Id)),
            active_frame: Rc::new(RefCell::new(None)),
        };
        entry.set_func_wrapper(func);
        entry
    }

    fn load_tags(&self, list: &Listing) {
        self.load_tags_count(list, TAG_PAGE);
    }

    fn load_tags_count(&self, list: &Listing, target_added: usize) {
        let filter = self.finder.filter();
        let seed = self.modes.random_seed();
        let mut added = 0usize;
        while added < target_added {
            let Some(from) = list.cursor() else {
                return;
            };
            let page = self.catalog.all_tag_page_with_seed(&filter, from, seed);
            for tag in &page.entries {
                self.library_chip(list, tag, true);
                added += 1;
            }
            list.loaded(page.next);
            if page.next.is_none() {
                break;
            }
        }
    }

    fn ensure_visible_tags(&self, list: &Listing) -> bool {
        if !list.started.get() || list.cursor().is_none() {
            return false;
        }
        let visible = list.chips.borrow().len();
        if visible >= TAG_PAGE {
            return false;
        }
        let before = list.chips.borrow().len();
        self.load_tags_count(list, TAG_PAGE - visible);
        list.chips.borrow().len() > before
    }

    fn load_types(&self, list: &Listing) {
        self.load_types_count(list, TAG_PAGE);
    }

    fn load_types_count(&self, list: &Listing, target_added: usize) {
        let filter = self.finder.filter();
        let seed = self.modes.random_seed();
        let mut added = 0usize;
        while added < target_added {
            let Some(from) = list.cursor() else {
                return;
            };
            let page = self
                .catalog
                .all_type_entry_page_with_seed(&filter, from, seed);
            let page_len = page.entries.len();
            for entry in &page.entries {
                let chip = self.type_chip(&list.flow, entry);
                chip.widget.set_visible(true);
                list.type_chips.borrow_mut().push(chip);
                added += 1;
            }
            list.loaded(page.next);
            if page.next.is_none() || page_len < TAG_PAGE {
                break;
            }
        }
    }

    fn ensure_visible_types(&self, list: &Listing) -> bool {
        if !list.started.get() || list.cursor().is_none() {
            return false;
        }
        let visible = list.type_chips.borrow().len();
        if visible >= TAG_PAGE {
            return false;
        }
        let before = list.type_chips.borrow().len();
        self.load_types_count(list, TAG_PAGE - visible);
        list.type_chips.borrow().len() > before
    }

    fn key(&self) -> ListingKey {
        (
            self.epoch.get(),
            self.modes.view_mode(),
            self.finder.filter(),
            self.modes.random_seed(),
            self.manual_expanded_types.borrow().clone(),
            self.manual_collapsed_types.borrow().clone(),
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
        if self.modes.is_grouped_mode() {
            all.extend(
                self.grouped_tag_chips
                    .borrow()
                    .iter()
                    .filter(|e| e.compact.root.get_visible())
                    .cloned(),
            );
            return;
        }
        all.extend(
            self.tags
                .chips
                .borrow()
                .iter()
                .filter(|e| e.compact.root.get_visible())
                .cloned(),
        );
    }

    pub(super) fn rebuild_type_chips(&self) {
        let mut all = self.type_ctrl.chips.borrow_mut();
        all.clear();
        all.extend(self.attached_type_chips.borrow().iter().cloned());
        all.extend(
            self.tags
                .type_chips
                .borrow()
                .iter()
                .filter(|e| e.widget.get_visible())
                .cloned(),
        );
    }

    fn ensure_list_filled(&self, list: &Listing, type_mode: bool) -> bool {
        if type_mode {
            self.ensure_visible_types(list)
        } else {
            self.ensure_visible_tags(list)
        }
    }

    fn load_grouped_types_page(&self, reset: bool) -> Vec<TypeEntry> {
        let filter = self.finder.filter();
        let seed = self.modes.random_seed();
        if reset {
            self.grouped_types.borrow_mut().clear();
            self.grouped_type_cursor.set(None);
            self.grouped_started.set(false);
        }
        let cursor = match self.grouped_started.get() {
            true => self.grouped_type_cursor.get(),
            false => Some(TagCursor::default()),
        };
        let Some(from) = cursor else {
            return Vec::new();
        };
        let page = self
            .catalog
            .all_type_entry_page_with_seed(&filter, from, seed);
        let mut added = Vec::new();
        {
            let mut list = self.grouped_types.borrow_mut();
            for entry in page.entries {
                if !list.iter().any(|e| e.tag_type == entry.tag_type) {
                    added.push(entry.clone());
                    list.push(entry);
                }
            }
            if reset && filter.is_empty() && seed.is_none() {
                let manual_col = self.manual_collapsed_types.borrow();
                let pinned_defaults: Vec<String> = self
                    .grouped_default_top
                    .borrow()
                    .iter()
                    .filter(|n| !manual_col.iter().any(|c| c == *n))
                    .cloned()
                    .collect();
                for name in self
                    .manual_expanded_types
                    .borrow()
                    .iter()
                    .chain(pinned_defaults.iter())
                {
                    let ty = TagType::from(name.as_str());
                    if self.catalog.knows_type(&ty)
                        && !list.iter().any(|e| e.tag_type == ty)
                    {
                        let entry = TypeEntry {
                            tag_type: ty,
                            match_kind: filter
                                .classify_type(&TagType::from(name.as_str())),
                        };
                        added.push(entry.clone());
                        list.push(entry);
                    }
                }
                list.sort_by(|a, b| {
                    self.catalog
                        .type_rank(&b.tag_type)
                        .cmp(&self.catalog.type_rank(&a.tag_type))
                        .then_with(|| {
                            a.tag_type.to_string().cmp(&b.tag_type.to_string())
                        })
                });
                if self.grouped_default_top.borrow().is_empty() {
                    let top: Vec<String> = list
                        .iter()
                        .take(DEFAULT_EXPANDED_TYPE_COUNT)
                        .map(|e| e.tag_type.to_string())
                        .collect();
                    self.grouped_default_top.replace(top);
                }
            }
        }
        self.grouped_started.set(true);
        self.grouped_type_cursor.set(page.next);
        self.grouped_more.set_visible(page.next.is_some());
        added
    }

    fn group_type_chip(
        &self,
        entry: &TypeEntry,
        expanded: bool,
        in_default_top: bool,
    ) -> gtk::Box {
        let tag_type = &entry.tag_type;
        let name = tag_type.to_string();
        let base_text = type_chip_text(tag_type);
        let func = self.modes.effective_func();
        let text = func.display_chip(&base_text);
        let (base_class, unremovable) = type_chip_classes(tag_type);
        let pal = style::tag_palette();
        let chip_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        chip_box.add_css_class(base_class);
        chip_box.add_css_class("tag-shape-host");
        set_class(&chip_box, "tag-chip-unremovable", unremovable);
        set_class(
            &chip_box,
            "tag-chip-exact",
            entry.match_kind == TypeMatch::Exact,
        );
        set_class(
            &chip_box,
            "tag-chip-indirect",
            entry.match_kind == TypeMatch::Indirect,
        );
        chip_box.set_widget_name(&format!("side-group-type-{name}"));
        chip_box.add_css_class("side-group-type-chip");
        chip_box.set_tooltip_text(Some(&if expanded {
            format!("{name}:* (クリックで折りたたむ / ドラッグで {name}:*)")
        } else {
            format!("{name}:* (クリックで展開 / ドラッグで {name}:*)")
        }));
        let shape = TagShape::new(TagShapeKind::Type, 26.0);
        shape.add_css_class("tag-shape-md");
        shape.add_css_class("tag-shape-bold");
        shape.set_style(if entry.match_kind == TypeMatch::Exact {
            pal.exact()
        } else if entry.match_kind == TypeMatch::Indirect {
            pal.indirect()
        } else if base_class == "tag-chip-forbidden" {
            pal.forbidden()
        } else if unremovable {
            pal.unremovable()
        } else {
            pal.outline_default()
        });
        let label = gtk::Label::new(Some(&name));
        label.add_css_class("tag-shape-type");
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(26);
        shape.set_single_child(Some(&label));
        if func != QueryFunc::Id {
            let frame = crate::kit::tag_shape::wrap_in_func_bracket(
                func.button_label(),
                func.menu_label(),
                pal.calm_teal,
                &shape,
            );
            chip_box.append(&frame);
        } else {
            chip_box.append(&shape);
        }
        let _ = text;

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (modes_c, tx_c, exp_c, col_c, name_c, box_c) = (
            self.modes.downgrade(),
            self.shell.tx.clone(),
            self.manual_expanded_types.clone(),
            self.manual_collapsed_types.clone(),
            name.clone(),
            chip_box.downgrade(),
        );
        click.connect_released(move |_, _, _, _| {
            if box_c
                .upgrade()
                .is_some_and(|w| w.has_css_class("tag-chip-editing"))
            {
                return;
            }
            if modes_c.upgrade().is_some_and(|m| m.is_preview_readonly()) {
                return;
            }
            let (next_exp, next_col) = toggle_type_group_override(
                &name_c,
                expanded,
                in_default_top,
                &exp_c.borrow(),
                &col_c.borrow(),
            );
            tx_c.emit(Msg::SetSideTypeOverrides(next_exp, next_col));
        });
        chip_box.add_controller(click);
        type_menu(&chip_box, &self.shell, tag_type.clone());

        let (modes_d, kind_d, box_d) = (
            self.modes.downgrade(),
            tag_type.clone(),
            chip_box.downgrade(),
        );
        dnd::drag_source(&chip_box, move |_| {
            if box_d
                .upgrade()
                .is_some_and(|w| w.has_css_class("tag-chip-editing"))
            {
                return None;
            }
            let func = modes_d
                .upgrade()
                .map_or(QueryFunc::Id, |m| m.effective_func());
            let (badge, expr) = group_type_drag_operand(&kind_d, func);
            Some((badge, dnd::provider(Payload::Operand(expr), &[])))
        });
        self.grouped_type_chips.borrow_mut().push((
            tag_type.clone(),
            chip_box.clone(),
            label,
        ));
        chip_box
    }

    fn build_group_frame(
        &self,
        entry: &TypeEntry,
        in_default_top: bool,
    ) -> gtk::Box {
        let tag_type = &entry.tag_type;
        let name = tag_type.to_string();
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 4);
        frame.set_widget_name(&format!("side-type-group-{name}"));
        frame.add_css_class("side-type-group-frame");

        let flow = chip_wrap();
        flow.append(&self.group_type_chip(entry, true, in_default_top));

        let filter = self.finder.filter();
        let seed = self.modes.random_seed();
        let page = self.catalog.tags_for_type_page_with_seed(
            tag_type,
            &filter,
            0,
            GROUP_TAG_INITIAL_LIMIT,
            seed,
        );
        for tag in &page.entries {
            let chip = build_library_tag_chip(
                &self.shell,
                &self.modes,
                &self.tag_ctrl,
                &self.attached_keys,
                &flow,
                tag,
                true,
                true,
            );
            self.grouped_tag_chips.borrow_mut().push(chip);
        }
        frame.append(&flow);

        if let Some(next) = page.next {
            let more = gtk::Button::from_icon_name("go-down-symbolic");
            more.set_widget_name(&format!("side-type-group-more-{name}"));
            more.add_css_class("flat");
            more.add_css_class("side-group-more-btn");
            more.set_halign(gtk::Align::Center);
            more.set_tooltip_text(Some("さらにタグを表示"));
            let offset = Cell::new(next.offset());
            let (
                catalog,
                shell,
                modes,
                tag_ctrl,
                attached_keys,
                grouped_chips,
                flow_c,
                scroller_c,
                width_c,
                ty_c,
                filter_c,
                more_c,
            ) = (
                self.catalog.clone(),
                self.shell.clone(),
                self.modes.clone(),
                self.tag_ctrl.clone(),
                self.attached_keys.clone(),
                self.grouped_tag_chips.clone(),
                flow.clone(),
                self.tags_scroll.downgrade(),
                self.tags_width.clone(),
                tag_type.clone(),
                filter,
                more.downgrade(),
            );
            more.connect_clicked(move |_| {
                let page = catalog.tags_for_type_page_with_seed(
                    &ty_c,
                    &filter_c,
                    offset.get(),
                    GROUP_TAG_INITIAL_LIMIT,
                    seed,
                );
                let mut added = Vec::new();
                for tag in &page.entries {
                    let entry = build_library_tag_chip(
                        &shell,
                        &modes,
                        &tag_ctrl,
                        &attached_keys,
                        &flow_c,
                        tag,
                        true,
                        true,
                    );
                    added.push(entry);
                }
                {
                    let mut all_ctrl = tag_ctrl.chips.borrow_mut();
                    for entry in &added {
                        all_ctrl.push(entry.clone());
                    }
                }
                grouped_chips.borrow_mut().extend(added);
                tag_ctrl.sync_styles();
                if let Some(sc) = scroller_c.upgrade() {
                    sync_wrap_compaction(
                        &sc,
                        &tag_ctrl.chips.borrow(),
                        &width_c,
                        true,
                    );
                }
                match page.next {
                    Some(next) => offset.set(next.offset()),
                    None => {
                        if let Some(btn) = more_c.upgrade() {
                            btn.set_visible(false);
                        }
                    }
                }
            });
            frame.append(&more);
        }
        frame
    }

    fn render_grouped_view(&self) {
        self.cancel_inline_edit();
        clear(&self.grouped_frames);
        self.grouped_types_flow.remove_all();
        self.grouped_tag_chips.borrow_mut().clear();
        self.grouped_type_chips.borrow_mut().clear();

        let types = self.grouped_types.borrow().clone();
        let top = self.grouped_default_top.borrow().clone();
        let (expanded, collapsed) = resolve_expanded_types_with_defaults(
            &types,
            &top,
            &self.manual_expanded_types.borrow(),
            &self.manual_collapsed_types.borrow(),
        );
        for entry in &expanded {
            let name = entry.tag_type.to_string();
            let in_top = if top.is_empty() {
                types
                    .iter()
                    .take(DEFAULT_EXPANDED_TYPE_COUNT)
                    .any(|e| e.tag_type == entry.tag_type)
            } else {
                top.iter().any(|t| t == &name)
            };
            let frame = self.build_group_frame(entry, in_top);
            self.grouped_frames.append(&frame);
        }
        for entry in &collapsed {
            let name = entry.tag_type.to_string();
            let in_top = if top.is_empty() {
                types
                    .iter()
                    .take(DEFAULT_EXPANDED_TYPE_COUNT)
                    .any(|e| e.tag_type == entry.tag_type)
            } else {
                top.iter().any(|t| t == &name)
            };
            let chip = self.group_type_chip(entry, false, in_top);
            self.grouped_types_flow.append(&chip);
        }
        self.grouped_more
            .set_visible(self.grouped_type_cursor.get().is_some());
        self.rebuild_tag_chips();
        self.tag_ctrl.retain_visible();
        self.sync_tag_compaction();
    }

    /// Reorder existing Grouped-mode Type frames and collapsed chips in place
    /// after a pure `type_rank` change without re-querying DuckDB.
    /// Returns `false` if a full reload via `tags_epoch` is needed.
    pub fn refresh_type_order(&self, updated_types: &[TagType]) -> bool {
        if self.modes.view_mode() != SideViewMode::Grouped
            || self.modes.random_seed().is_some()
            || !self.grouped_started.get()
        {
            return false;
        }
        let all_known = {
            let list = self.grouped_types.borrow();
            self.grouped_type_cursor.get().is_none()
                || updated_types
                    .iter()
                    .all(|ty| list.iter().any(|e| &e.tag_type == ty))
        };
        if !all_known {
            return false;
        }
        let mut by_frame: std::collections::HashMap<TagType, gtk::Widget> =
            std::collections::HashMap::new();
        let mut cur = self.grouped_frames.first_child();
        while let Some(w) = cur {
            cur = w.next_sibling();
            if let Some(ty) = w.widget_name().strip_prefix("side-type-group-") {
                by_frame.insert(TagType::from(ty), w);
            }
        }
        let (next_expanded, next_collapsed) = {
            let mut list = self.grouped_types.borrow_mut();
            list.sort_by(|a, b| {
                self.catalog
                    .type_rank(&b.tag_type)
                    .cmp(&self.catalog.type_rank(&a.tag_type))
                    .then_with(|| {
                        a.tag_type.to_string().cmp(&b.tag_type.to_string())
                    })
            });
            resolve_expanded_types_with_defaults(
                &list,
                &self.grouped_default_top.borrow(),
                &self.manual_expanded_types.borrow(),
                &self.manual_collapsed_types.borrow(),
            )
        };
        let same_set = by_frame.len() == next_expanded.len()
            && next_expanded
                .iter()
                .all(|e| by_frame.contains_key(&e.tag_type));
        if !same_set {
            return false;
        }
        let mut prev_w: Option<gtk::Widget> = None;
        for entry in &next_expanded {
            if let Some(w) = by_frame.get(&entry.tag_type) {
                self.grouped_frames.reorder_child_after(w, prev_w.as_ref());
                prev_w = Some(w.clone());
            }
        }
        let mut by_chip: std::collections::HashMap<TagType, gtk::Widget> =
            std::collections::HashMap::new();
        let mut cur_c = self.grouped_types_flow.first_child();
        while let Some(w) = cur_c {
            cur_c = w.next_sibling();
            if let Some(ty) = w.widget_name().strip_prefix("side-group-type-") {
                by_chip.insert(TagType::from(ty), w);
            }
        }
        let mut prev_c: Option<gtk::Widget> = None;
        for entry in &next_collapsed {
            if let Some(w) = by_chip.get(&entry.tag_type) {
                w.insert_after(&self.grouped_types_flow, prev_c.as_ref());
                prev_c = Some(w.clone());
            }
        }
        self.grouped_types_flow.queue_resize();
        true
    }

    pub(super) fn show_lists(&self) {
        let mode = self.modes.view_mode();
        let grouped = mode == SideViewMode::Grouped;
        self.grouped_box.set_visible(grouped);
        self.tags.flow.set_visible(!grouped);
        if grouped {
            self.tags.more.set_visible(false);
            let key = self.key();
            let prev = self.grouped_loaded_for.borrow().clone();
            if prev.as_ref() != Some(&key) {
                let data_same = prev.as_ref().is_some_and(|p| {
                    p.0 == key.0 && p.1 == key.1 && p.2 == key.2 && p.3 == key.3
                });
                let all_expanded_loaded =
                    if !key.2.is_empty() || key.3.is_some() {
                        true
                    } else {
                        let list = self.grouped_types.borrow();
                        let exp = self.manual_expanded_types.borrow();
                        exp.iter().all(|name| {
                            list.iter().any(|e| e.tag_type.as_str() == name)
                        })
                    };
                let skip_db_reload = data_same
                    && self.grouped_started.get()
                    && all_expanded_loaded;
                self.grouped_loaded_for.replace(Some(key));
                if !skip_db_reload {
                    let _ = self.load_grouped_types_page(true);
                }
                self.render_grouped_view();
            } else {
                self.tag_ctrl.sync_styles();
            }
            return;
        }
        let type_mode = mode == SideViewMode::Types;
        let mut rebuilt = false;
        if self.fresh(&self.tags) {
            self.cancel_inline_edit();
            rebuilt = true;
            if type_mode {
                self.load_types(&self.tags);
            } else {
                self.load_tags(&self.tags);
            }
        } else if self.ensure_list_filled(&self.tags, type_mode) {
            rebuilt = true;
        }
        self.tags.more.set_visible(self.tags.next.get().is_some());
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

    pub fn load_more(&self, _list: TagList) {
        let mode = self.modes.view_mode();
        if mode == SideViewMode::Grouped {
            if self.grouped_type_cursor.get().is_none() {
                return;
            }
            let added = self.load_grouped_types_page(false);
            if added.is_empty() {
                return;
            }
            let top = self.grouped_default_top.borrow().clone();
            let manual_exp = self.manual_expanded_types.borrow();
            let manual_col = self.manual_collapsed_types.borrow();
            for entry in &added {
                let name = entry.tag_type.to_string();
                let in_top = top.iter().any(|t| t == &name);
                let is_exp = (in_top && !manual_col.iter().any(|n| n == &name))
                    || manual_exp.iter().any(|n| n == &name);
                if is_exp {
                    let frame = self.build_group_frame(entry, in_top);
                    self.grouped_frames.append(&frame);
                } else {
                    let chip = self.group_type_chip(entry, false, in_top);
                    self.grouped_types_flow.append(&chip);
                }
            }
            self.grouped_more
                .set_visible(self.grouped_type_cursor.get().is_some());
            self.rebuild_tag_chips();
            self.tag_ctrl.retain_visible();
            self.sync_tag_compaction();
            return;
        }
        let type_mode = mode == SideViewMode::Types;
        if type_mode {
            self.load_types(&self.tags);
            self.rebuild_type_chips();
            self.type_ctrl.retain_visible();
        } else {
            self.load_tags(&self.tags);
            self.rebuild_tag_chips();
            self.tag_ctrl.sync_styles();
            self.sync_tag_compaction();
        }
    }
}

pub(super) fn group_type_drag_operand(
    tag_type: &TagType,
    func: QueryFunc,
) -> (String, String) {
    let base = format!("{tag_type}:*");
    (func.display_chip(&base), func.apply(&base))
}

#[allow(clippy::too_many_arguments)]
fn build_library_tag_chip(
    shell: &UiShell,
    modes: &SideModeController,
    tag_ctrl: &Rc<TagSelectionController>,
    attached_keys: &Rc<RefCell<Vec<TypedTag>>>,
    flow: &WrapBox,
    tag: &TypedTag,
    visible: bool,
    label_only: bool,
) -> ChipEntry {
    let removable = can_delete_library_tag(tag);
    let (base_class, unremovable) = tag_chip_classes(tag, removable);
    let prefix_owned = (!label_only).then(|| format!("{}:", tag.tag_type()));
    let label_text = format_tag_label(tag);
    let full_text = format_tag_display(tag);
    let display_base = if label_only {
        label_text.clone()
    } else {
        full_text.clone()
    };
    let func = modes.effective_func();
    let shown_display = func.display_chip(&display_base);
    let shown_tooltip = func.display_chip(&full_text);
    let known = selectable_tag_chip(
        TagChipSpec {
            prefix: prefix_owned.as_deref(),
            label_text: &label_text,
            suffix: None,
            full_display: &shown_display,
            tooltip: &shown_tooltip,
            base_class,
            tag,
            origin: Origin::Library,
        },
        tag_ctrl,
        attached_keys,
    );
    let root = &known.root;
    set_class(root, "tag-chip-unremovable", unremovable);
    known.set_func_wrapper(func);
    root.set_visible(visible);
    let zone = Zone::Chip(tag.clone(), Origin::Library);
    dnd::drop_target(root, &shell.tx, move || zone.clone());
    tag_menu_with_mode(
        root,
        shell,
        tag.clone(),
        Origin::Library,
        false,
        label_only,
    );
    flow.append(root);
    ChipEntry {
        tag: tag.clone(),
        compact: known,
        base_class,
        base_display: display_base,
        base_tooltip: full_text,
    }
}
