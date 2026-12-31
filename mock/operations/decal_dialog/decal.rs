use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;

use super::{build_direction_cards, DecalSide, AUTO_TYPE_MODE_THRESHOLD};
use crate::domain::identicon::is_always_icon_label;
use crate::kit::identicon::label_identicon_widget;
use crate::kit::overlay::{Modal, WeakModal};
use crate::kit::tag_shape::{TagShape, TagShapeKind};
use crate::kit::wrap_box::WrapBox;
use crate::kit::{resource_icon_image, scrolled, set_class, style};
use crate::operations::decal::{
    build_type_query_from_selection, parse_type_query, DecalEntry,
    DecalEntryKind,
};

const MAX_TAG_BUTTON_CONTENT_WIDTH: i32 = 176;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewMode {
    Tag,
    Type,
}

fn mode_stack_name(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Tag => "tag",
        ViewMode::Type => "type",
    }
}

#[derive(Clone)]
pub struct DecalDialogForm {
    pub root: gtk::Box,
    current_query: Rc<RefCell<String>>,
    pub(super) valid: Rc<Cell<bool>>,
}

impl DecalDialogForm {
    pub fn effective_query(&self) -> Result<String, String> {
        let query = self.current_query.borrow().trim().to_string();
        if query.is_empty() {
            return Err("複写するタグを 1 つ以上選択してください".into());
        }
        parse_type_query(&query)?;
        Ok(query)
    }

    #[cfg(test)]
    pub fn is_submittable(&self) -> bool {
        self.valid.get()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::operations) struct DecalTypeGroup {
    pub(in crate::operations) key: String,
    pub(in crate::operations) base_label: String,
    pub(in crate::operations) is_special: bool,
    pub(in crate::operations) entry_indices: Vec<usize>,
}

fn entry_group_meta(entry: &DecalEntry) -> (String, String, bool) {
    match &entry.kind {
        DecalEntryKind::Tag(tag) => {
            let key = tag.tag_type().to_string();
            (format!("{key}:"), key, false)
        }
        DecalEntryKind::FileLink { .. } => {
            ("filelink:".to_string(), "filelink".to_string(), true)
        }
        DecalEntryKind::Name(_) => {
            ("name:".to_string(), "name".to_string(), true)
        }
    }
}

pub(in crate::operations) fn group_decal_entries(
    entries: &[DecalEntry],
) -> Vec<DecalTypeGroup> {
    let mut groups: Vec<DecalTypeGroup> = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        let (base_label, key, is_special) = entry_group_meta(entry);
        let found = groups
            .iter_mut()
            .find(|g| g.is_special == is_special && g.key == key);
        match found {
            Some(group) => group.entry_indices.push(idx),
            None => groups.push(DecalTypeGroup {
                key,
                base_label,
                is_special,
                entry_indices: vec![idx],
            }),
        }
    }
    groups
}

pub(in crate::operations) fn format_group_label(
    base: &str,
    selected: usize,
    total: usize,
) -> String {
    if total <= 1 {
        return base.to_string();
    }
    if selected == 0 || selected == total {
        format!("{base} ({total})")
    } else {
        format!("{base} ({selected}/{total})")
    }
}

fn entry_button_parts(entry: &DecalEntry) -> (String, String, String) {
    match &entry.kind {
        DecalEntryKind::Tag(tag) => (
            tag.tag_type().to_string(),
            tag.as_str(),
            entry.display.clone(),
        ),
        DecalEntryKind::FileLink {
            display,
            source_type,
            ..
        } => (
            "filelink".to_string(),
            display.clone(),
            format!(
                "filelink:{display} (TypeQuery: {}:)",
                source_type.as_str()
            ),
        ),
        DecalEntryKind::Name(tag) => {
            let val = tag.as_str();
            (
                "name".to_string(),
                val.clone(),
                format!("name:{val} (明示指定時のみ)"),
            )
        }
    }
}

fn build_list_header(
    initial_mode: ViewMode,
) -> (gtk::Box, gtk::ToggleButton, gtk::Stack, gtk::Stack) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("decal-list-header");
    row.set_halign(gtk::Align::Center);

    let toggle = gtk::ToggleButton::new();
    toggle.set_widget_name("decal-mode-toggle");
    toggle.add_css_class("decal-type-mode-btn");
    toggle.set_valign(gtk::Align::Center);
    toggle.set_tooltip_text(Some("Tag / Type 表示を切り替え"));

    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    inner.set_halign(gtk::Align::Center);
    inner.set_valign(gtk::Align::Center);

    let icon_stack = gtk::Stack::new();
    icon_stack.set_hhomogeneous(true);
    icon_stack.set_vhomogeneous(true);
    icon_stack.set_transition_type(gtk::StackTransitionType::None);
    icon_stack.add_named(
        &resource_icon_image("typedtag-symbolic.svg", "decal-mode-tag", 17),
        Some("tag"),
    );
    icon_stack.add_named(
        &resource_icon_image(
            "typedtag-type-symbolic.svg",
            "decal-mode-type",
            17,
        ),
        Some("type"),
    );

    let label_stack = gtk::Stack::new();
    label_stack.set_hhomogeneous(true);
    label_stack.set_vhomogeneous(true);
    label_stack.set_transition_type(gtk::StackTransitionType::None);
    let tag_lbl = gtk::Label::new(Some("Tag"));
    tag_lbl.add_css_class("decal-mode-label");
    let type_lbl = gtk::Label::new(Some("Type"));
    type_lbl.add_css_class("decal-mode-label");
    label_stack.add_named(&tag_lbl, Some("tag"));
    label_stack.add_named(&type_lbl, Some("type"));

    let initial_name = mode_stack_name(initial_mode);
    icon_stack.set_visible_child_name(initial_name);
    label_stack.set_visible_child_name(initial_name);

    inner.append(&icon_stack);
    inner.append(&label_stack);
    toggle.set_child(Some(&inner));
    toggle.set_active(initial_mode == ViewMode::Type);

    row.append(&toggle);
    (row, toggle, icon_stack, label_stack)
}

fn build_list_footer() -> (gtk::Box, gtk::Button, gtk::Button) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_widget_name("decal-list-footer");
    row.add_css_class("decal-list-footer");
    row.set_halign(gtk::Align::Center);

    let select_all = gtk::Button::with_label("All");
    select_all.set_widget_name("decal-select-all");
    select_all.add_css_class("decal-footer-btn");
    select_all.set_tooltip_text(Some("すべて選択 (name: を除く)"));
    let deselect_all = gtk::Button::with_label("Clear");
    deselect_all.set_widget_name("decal-deselect-all");
    deselect_all.add_css_class("decal-footer-btn");
    deselect_all.set_tooltip_text(Some("すべて解除"));
    row.append(&select_all);
    row.append(&deselect_all);
    (row, select_all, deselect_all)
}

fn make_tag_toggle(
    idx: usize,
    entry: &DecalEntry,
) -> (gtk::ToggleButton, TagShape) {
    let (key, val, tip) = entry_button_parts(entry);
    let full_text = format!("{key}:{val}");
    let probe = gtk::Label::new(Some(&full_text));
    let (_, full_width, _, _) = probe.measure(gtk::Orientation::Horizontal, -1);

    let btn = gtk::ToggleButton::new();
    btn.set_widget_name(&format!("decal-tag-btn-{idx}"));
    btn.add_css_class("decal-type-toggle");
    btn.add_css_class("decal-shape-btn");
    btn.set_tooltip_text(Some(&tip));

    let shape = TagShape::new(TagShapeKind::Tag, 27.0);
    shape.add_css_class("tag-shape-md");
    shape.set_style(style::tag_palette().decal_unchecked());
    let ty = gtk::Label::new(Some(&key));
    ty.add_css_class("tag-shape-type");
    shape.set_type_child(Some(&ty));

    if is_always_icon_label(&key, &val)
        || full_width > MAX_TAG_BUTTON_CONTENT_WIDTH
    {
        shape.set_label_child(Some(&label_identicon_widget(&val)));
    } else {
        let lbl = gtk::Label::new(Some(&val));
        lbl.add_css_class("tag-shape-label");
        shape.set_label_child(Some(&lbl));
    }
    btn.set_child(Some(&shape));
    (btn, shape)
}

fn make_type_toggle(
    key: &str,
    text: &str,
    tooltip: &str,
) -> (gtk::ToggleButton, gtk::Label, TagShape) {
    let clean = text.replace(": ", " ").trim_end_matches(':').to_string();
    let label = gtk::Label::new(Some(&clean));
    label.add_css_class("tag-shape-type");
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label.set_max_width_chars(24);
    let shape = TagShape::new(TagShapeKind::Type, 27.0);
    shape.add_css_class("tag-shape-md");
    shape.set_style(style::tag_palette().decal_unchecked());
    shape.set_single_child(Some(&label));
    let btn = gtk::ToggleButton::new();
    btn.set_widget_name(&format!("decal-type-btn-{key}"));
    btn.add_css_class("decal-type-toggle");
    btn.add_css_class("decal-shape-btn");
    btn.set_child(Some(&shape));
    btn.set_tooltip_text(Some(tooltip));
    (btn, label, shape)
}

fn wrap_scroll(child: &WrapBox, max_height: i32) -> gtk::ScrolledWindow {
    let scroller = scrolled(child, false);
    scroller.set_vexpand(false);
    scroller.set_overlay_scrolling(false);
    scroller.set_propagate_natural_height(true);
    scroller.set_max_content_height(max_height);
    scroller
}

fn new_button_wraps(
    normal_name: &str,
    special_name: &str,
) -> (gtk::Box, WrapBox, WrapBox) {
    let container = gtk::Box::new(gtk::Orientation::Vertical, 6);
    container.set_valign(gtk::Align::Center);
    container.set_margin_top(2);
    container.set_margin_bottom(2);
    container.set_margin_start(2);
    container.set_margin_end(2);

    let normal_wrap = WrapBox::new_centered(6, 6);
    normal_wrap.set_widget_name(normal_name);
    normal_wrap.set_margin_top(2);
    normal_wrap.set_margin_bottom(2);
    normal_wrap.set_margin_start(2);
    normal_wrap.set_margin_end(2);

    let special_wrap = WrapBox::new_centered(6, 6);
    special_wrap.set_widget_name(special_name);
    special_wrap.set_margin_top(2);
    special_wrap.set_margin_bottom(2);
    special_wrap.set_margin_start(2);
    special_wrap.set_margin_end(2);

    (container, normal_wrap, special_wrap)
}

fn append_button_sections(
    container: &gtk::Box,
    normal_wrap: &WrapBox,
    special_wrap: &WrapBox,
    has_normal: bool,
    has_special: bool,
) {
    if has_normal {
        container.append(&wrap_scroll(normal_wrap, 168));
    }
    if has_normal && has_special {
        let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
        sep.set_widget_name("decal-special-sep");
        sep.add_css_class("decal-special-sep");
        container.append(&sep);
    }
    if has_special {
        container.append(&wrap_scroll(special_wrap, 120));
    }
}

struct SyncState {
    entries: Vec<DecalEntry>,
    groups: Vec<DecalTypeGroup>,
    mode: Cell<ViewMode>,
    buttons_stack: glib::WeakRef<gtk::Stack>,
    tag_btns: RefCell<
        Vec<(glib::WeakRef<gtk::ToggleButton>, glib::WeakRef<TagShape>)>,
    >,
    type_btns: RefCell<
        Vec<(
            glib::WeakRef<gtk::ToggleButton>,
            glib::WeakRef<gtk::Label>,
            glib::WeakRef<TagShape>,
        )>,
    >,
    selected: RefCell<Vec<bool>>,
    query_entry: glib::WeakRef<gtk::Entry>,
    error_lbl: glib::WeakRef<gtk::Label>,
    count_lbl: glib::WeakRef<gtk::Label>,
    current_query: Rc<RefCell<String>>,
    valid: Rc<Cell<bool>>,
    syncing: Cell<bool>,
    modal: Option<WeakModal>,
}

impl SyncState {
    fn sync_buttons(&self, selected: &[bool]) {
        let pal = style::tag_palette();
        for (&on, (btn_ref, shape_ref)) in
            selected.iter().zip(self.tag_btns.borrow().iter())
        {
            if let Some(btn) = btn_ref.upgrade() {
                btn.set_active(on);
                btn.remove_css_class("decal-type-toggle-partial");
            }
            if let Some(sh) = shape_ref.upgrade() {
                sh.set_style(if on {
                    pal.decal_checked()
                } else {
                    pal.decal_unchecked()
                });
                set_class(&sh, "tag-shape-bold", on);
            }
        }
        for (group, (btn_ref, lbl_ref, shape_ref)) in
            self.groups.iter().zip(self.type_btns.borrow().iter())
        {
            let total = group.entry_indices.len();
            let on_count =
                group.entry_indices.iter().filter(|&&i| selected[i]).count();
            let partial = on_count > 0 && on_count < total;
            if let Some(btn) = btn_ref.upgrade() {
                btn.set_active(on_count > 0);
                set_class(&btn, "decal-type-toggle-partial", partial);
            }
            if let Some(sh) = shape_ref.upgrade() {
                sh.set_style(if partial {
                    pal.decal_partial()
                } else if on_count > 0 {
                    pal.decal_checked()
                } else {
                    pal.decal_unchecked()
                });
                set_class(&sh, "tag-shape-bold", on_count > 0);
            }
            if let Some(lbl) = lbl_ref.upgrade() {
                let raw =
                    format_group_label(&group.base_label, on_count, total);
                let clean =
                    raw.replace(": ", " ").trim_end_matches(':').to_string();
                lbl.set_text(&clean);
            }
        }
    }

    fn refresh_ui(&self, selected: &[bool], is_valid: bool, err: Option<&str>) {
        self.sync_buttons(selected);
        let checked_count = selected.iter().filter(|&&v| v).count();
        if let Some(count_lbl) = self.count_lbl.upgrade() {
            count_lbl
                .set_text(&format!("{checked_count} / {}", self.entries.len()));
        }
        self.valid.set(is_valid);
        if let Some(modal) = &self.modal {
            modal.set_primary_sensitive(is_valid);
        }
        if let Some(query_entry) = self.query_entry.upgrade() {
            set_class(&query_entry, "decal-query-entry-error", err.is_some());
        }
        if let Some(error_lbl) = self.error_lbl.upgrade() {
            match err {
                Some(msg) => {
                    error_lbl.set_text(msg);
                    error_lbl.set_tooltip_text(Some(msg));
                }
                None => {
                    error_lbl.set_text("");
                    error_lbl.set_tooltip_text(None);
                }
            }
        }
    }

    fn apply_selection_and_query(&self) {
        let selected = self.selected.borrow().clone();
        let checked_count = selected.iter().filter(|&&v| v).count();
        let query = build_type_query_from_selection(&self.entries, &selected);
        *self.current_query.borrow_mut() = query.clone();
        if let Some(query_entry) = self.query_entry.upgrade() {
            query_entry.set_text(&query);
        }
        let err = (checked_count == 0)
            .then_some("複写するタグを 1 つ以上選択してください");
        self.refresh_ui(&selected, checked_count > 0, err);
    }

    fn toggle_entry(&self, idx: usize, active: bool) {
        if self.syncing.replace(true) {
            return;
        }
        self.selected.borrow_mut()[idx] = active;
        self.apply_selection_and_query();
        self.syncing.set(false);
    }

    fn toggle_group(&self, group_idx: usize, active: bool) {
        if self.syncing.replace(true) {
            return;
        }
        {
            let mut selected = self.selected.borrow_mut();
            for &entry_idx in &self.groups[group_idx].entry_indices {
                selected[entry_idx] = active;
            }
        }
        self.apply_selection_and_query();
        self.syncing.set(false);
    }

    fn sync_from_query(&self) {
        if self.syncing.replace(true) {
            return;
        }
        let Some(query_entry) = self.query_entry.upgrade() else {
            self.syncing.set(false);
            return;
        };
        let raw = query_entry.text().to_string();
        let trimmed = raw.trim().to_string();
        *self.current_query.borrow_mut() = trimmed.clone();
        if trimmed.is_empty() {
            let cleared = vec![false; self.entries.len()];
            *self.selected.borrow_mut() = cleared.clone();
            self.refresh_ui(
                &cleared,
                false,
                Some("複写するタグを 1 つ以上選択してください"),
            );
            self.syncing.set(false);
            return;
        }
        match parse_type_query(&trimmed) {
            Ok(parsed) => {
                let next: Vec<bool> = self
                    .entries
                    .iter()
                    .map(|e| parsed.matches_entry(e))
                    .collect();
                let count = next.iter().filter(|&&v| v).count();
                *self.selected.borrow_mut() = next.clone();
                let err = (count == 0).then_some("一致するタグがありません");
                self.refresh_ui(&next, count > 0, err);
            }
            Err(msg) => {
                let current = self.selected.borrow().clone();
                self.refresh_ui(&current, false, Some(&msg));
            }
        }
        self.syncing.set(false);
    }

    fn set_all(&self, active: bool) {
        if self.syncing.replace(true) {
            return;
        }
        *self.selected.borrow_mut() = if active {
            self.entries.iter().map(|e| !e.explicit_only).collect()
        } else {
            vec![false; self.entries.len()]
        };
        self.apply_selection_and_query();
        self.syncing.set(false);
    }

    fn init_button_pages(self: &Rc<Self>) {
        let (tag_box, tag_normal, tag_special) =
            new_button_wraps("decal-tag-wrap", "decal-tag-special-wrap");
        let tag_has_normal = self.entries.iter().any(|e| !e.is_special);
        let tag_has_special = self.entries.iter().any(|e| e.is_special);
        let mut tag_btns = Vec::with_capacity(self.entries.len());
        for (idx, entry) in self.entries.iter().enumerate() {
            let (btn, sh) = make_tag_toggle(idx, entry);
            let st = self.clone();
            btn.connect_toggled(move |b| {
                st.toggle_entry(idx, b.is_active());
            });
            if entry.is_special {
                tag_special.append(&btn);
            } else {
                tag_normal.append(&btn);
            }
            tag_btns.push((btn.downgrade(), sh.downgrade()));
        }
        append_button_sections(
            &tag_box,
            &tag_normal,
            &tag_special,
            tag_has_normal,
            tag_has_special,
        );
        self.tag_btns.replace(tag_btns);
        if let Some(stack) = self.buttons_stack.upgrade() {
            stack.add_named(&tag_box, Some("tag"));
        }

        let (type_box, type_normal, type_special) =
            new_button_wraps("decal-type-wrap", "decal-special-wrap");
        let type_has_normal = self.groups.iter().any(|g| !g.is_special);
        let type_has_special = self.groups.iter().any(|g| g.is_special);
        let mut type_btns = Vec::with_capacity(self.groups.len());
        for (idx, group) in self.groups.iter().enumerate() {
            let tip = group
                .entry_indices
                .iter()
                .map(|&i| entry_button_parts(&self.entries[i]).2)
                .collect::<Vec<_>>()
                .join("\n");
            let (btn, lbl, sh) =
                make_type_toggle(&group.key, &group.base_label, &tip);
            let st = self.clone();
            btn.connect_toggled(move |b| {
                st.toggle_group(idx, b.is_active());
            });
            if group.is_special {
                type_special.append(&btn);
            } else {
                type_normal.append(&btn);
            }
            type_btns.push((btn.downgrade(), lbl.downgrade(), sh.downgrade()));
        }
        append_button_sections(
            &type_box,
            &type_normal,
            &type_special,
            type_has_normal,
            type_has_special,
        );
        self.type_btns.replace(type_btns);
        if let Some(stack) = self.buttons_stack.upgrade() {
            stack.add_named(&type_box, Some("type"));
            stack.set_visible_child_name(mode_stack_name(self.mode.get()));
        }
    }
}

pub(super) fn build_decal_modal_form_inner(
    from: &DecalSide,
    to: &DecalSide,
    entries: &[DecalEntry],
    modal: Option<&Modal>,
    compact: bool,
) -> DecalDialogForm {
    let root =
        gtk::Box::new(gtk::Orientation::Vertical, if compact { 8 } else { 12 });
    let (direction_cards, count_lbl) = build_direction_cards(from, to, compact);
    root.append(&direction_cards);

    let initial_mode = if entries.len() > AUTO_TYPE_MODE_THRESHOLD {
        ViewMode::Type
    } else {
        ViewMode::Tag
    };

    let list_block = gtk::Box::new(gtk::Orientation::Vertical, 4);
    list_block.add_css_class("decal-list-block");
    let (list_header, mode_toggle, icon_stack, label_stack) =
        build_list_header(initial_mode);
    let buttons_stack = gtk::Stack::new();
    buttons_stack.set_widget_name("decal-buttons-stack");
    buttons_stack.set_hhomogeneous(true);
    buttons_stack.set_vhomogeneous(true);
    buttons_stack.set_transition_type(gtk::StackTransitionType::None);
    let (list_footer, select_all, deselect_all) = build_list_footer();
    let has_non_explicit = entries.iter().any(|e| !e.explicit_only);
    select_all.set_sensitive(has_non_explicit);
    list_block.append(&list_header);
    list_block.append(&buttons_stack);
    list_block.append(&list_footer);
    root.append(&list_block);

    let query_section =
        gtk::Box::new(gtk::Orientation::Vertical, if compact { 4 } else { 6 });
    let query_entry = gtk::Entry::new();
    query_entry.set_widget_name("decal-type-query-entry");
    query_entry.add_css_class("decal-query-entry");
    query_entry.set_hexpand(true);
    query_entry.set_placeholder_text(Some("TypeQuery (例: *: - path:)"));
    query_section.append(&query_entry);

    let error_lbl = gtk::Label::new(Some(""));
    error_lbl.set_widget_name("decal-query-error");
    error_lbl.add_css_class("decal-error-label");
    error_lbl.set_halign(gtk::Align::Center);
    error_lbl.set_wrap(false);
    error_lbl.set_ellipsize(pango::EllipsizeMode::End);
    error_lbl.set_max_width_chars(if compact { 32 } else { 48 });
    error_lbl.set_visible(true);
    query_section.append(&error_lbl);
    root.append(&query_section);

    let initial_selected: Vec<bool> =
        entries.iter().map(|e| !e.explicit_only).collect();
    let current_query = Rc::new(RefCell::new(String::new()));
    let valid = Rc::new(Cell::new(false));
    let state = Rc::new(SyncState {
        entries: entries.to_vec(),
        groups: group_decal_entries(entries),
        mode: Cell::new(initial_mode),
        buttons_stack: buttons_stack.downgrade(),
        tag_btns: RefCell::new(Vec::new()),
        type_btns: RefCell::new(Vec::new()),
        selected: RefCell::new(initial_selected),
        query_entry: query_entry.downgrade(),
        error_lbl: error_lbl.downgrade(),
        count_lbl: count_lbl.downgrade(),
        current_query: current_query.clone(),
        valid: valid.clone(),
        syncing: Cell::new(true),
        modal: modal.map(Modal::downgrade),
    });
    state.init_button_pages();
    state.apply_selection_and_query();
    state.syncing.set(false);

    let st_mode = state.clone();
    let icon_weak = icon_stack.downgrade();
    let label_weak = label_stack.downgrade();
    mode_toggle.connect_toggled(move |b| {
        let next = if b.is_active() {
            ViewMode::Type
        } else {
            ViewMode::Tag
        };
        let name = mode_stack_name(next);
        if let Some(s) = icon_weak.upgrade() {
            s.set_visible_child_name(name);
        }
        if let Some(s) = label_weak.upgrade() {
            s.set_visible_child_name(name);
        }
        st_mode.mode.set(next);
        if let Some(s) = st_mode.buttons_stack.upgrade() {
            s.set_visible_child_name(name);
        }
    });
    let st_sel = state.clone();
    select_all.connect_clicked(move |_| st_sel.set_all(true));
    let st_desel = state.clone();
    deselect_all.connect_clicked(move |_| st_desel.set_all(false));

    let st_q = state.clone();
    query_entry.connect_changed(move |_| st_q.sync_from_query());
    if let Some(modal) = modal {
        let modal_ok = modal.downgrade();
        query_entry.connect_activate(move |_| modal_ok.submit(0));

        let (modal_map, valid_map) = (modal.downgrade(), valid.clone());
        root.connect_map(move |_| {
            modal_map.set_primary_sensitive(valid_map.get());
        });
    }

    DecalDialogForm {
        root,
        current_query,
        valid,
    }
}

/// Build the centered decal modal form with mini-cards, Tag/Type toggle,
/// label identicon compaction, and live bidirectional TypeQuery sync.
pub fn build_decal_modal_form(
    from: &DecalSide,
    to: &DecalSide,
    entries: &[DecalEntry],
    modal: &Modal,
) -> DecalDialogForm {
    build_decal_modal_form_inner(from, to, entries, Some(modal), false)
}
