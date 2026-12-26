use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;

use super::identicon::label_identicon_widget;
use super::overlay::Modal;
use super::wrap_box::WrapBox;
use super::{resource_icon_image, scrolled, set_class, stack_icon_with_badge};
use crate::model::decal::{
    build_type_query_from_selection, parse_type_query, DecalEntry,
    DecalEntryKind,
};
use crate::model::dir_drop::DirDropAnalysis;

pub const AUTO_TYPE_MODE_THRESHOLD: usize = 12;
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

pub enum DecalSide {
    Single {
        title: String,
        icon: gtk::Widget,
        kind_icon: Option<gtk::Widget>,
    },
    Stack {
        titles: Vec<String>,
    },
}

#[cfg(test)]
impl DecalSide {
    pub fn single_icon(title: &str, icon_name: &str) -> Self {
        let img = gtk::Image::from_icon_name(icon_name);
        img.set_pixel_size(32);
        Self::Single {
            title: title.to_string(),
            icon: img.upcast(),
            kind_icon: None,
        }
    }

    pub fn single_with_kind(
        title: &str,
        icon_name: &str,
        kind_icon: gtk::Widget,
    ) -> Self {
        let img = gtk::Image::from_icon_name(icon_name);
        img.set_pixel_size(32);
        Self::Single {
            title: title.to_string(),
            icon: img.upcast(),
            kind_icon: Some(kind_icon),
        }
    }
}

#[derive(Clone)]
pub struct DecalDialogForm {
    pub root: gtk::Box,
    current_query: Rc<RefCell<String>>,
    valid: Rc<Cell<bool>>,
}

impl DecalDialogForm {
    pub fn effective_query(&self) -> Result<String, String> {
        let query = self.current_query.borrow().trim().to_string();
        if query.is_empty() {
            return Err("コピーするタグを 1 つ以上選択してください".into());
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
struct DecalTypeGroup {
    key: String,
    base_label: String,
    is_special: bool,
    entry_indices: Vec<usize>,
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

fn group_decal_entries(entries: &[DecalEntry]) -> Vec<DecalTypeGroup> {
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

fn format_group_label(base: &str, selected: usize, total: usize) -> String {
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

fn build_mini_card(side: &DecalSide, compact: bool) -> gtk::Widget {
    let card =
        gtk::Box::new(gtk::Orientation::Vertical, if compact { 4 } else { 6 });
    card.add_css_class("decal-mini-card");
    card.set_size_request(if compact { 112 } else { 156 }, -1);
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);

    let (icon_widget, title_widget, tooltip, kind_badge): (
        gtk::Widget,
        gtk::Widget,
        String,
        Option<gtk::Widget>,
    ) = match side {
        DecalSide::Single {
            title,
            icon,
            kind_icon,
        } => {
            icon.add_css_class("decal-mini-card-icon");
            icon.set_halign(gtk::Align::Center);
            icon.set_valign(gtk::Align::Center);

            let lbl = gtk::Label::new(Some(title));
            lbl.add_css_class("decal-mini-card-label");
            lbl.set_ellipsize(pango::EllipsizeMode::Middle);
            lbl.set_max_width_chars(if compact { 11 } else { 16 });
            lbl.set_halign(gtk::Align::Center);
            (icon.clone(), lbl.upcast(), title.clone(), kind_icon.clone())
        }
        DecalSide::Stack { titles } => {
            card.add_css_class("decal-mini-card-stack");
            let icon = stack_icon_with_badge(
                if compact { 26 } else { 32 },
                titles.len(),
            );

            let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            title_row.set_halign(gtk::Align::Center);
            let first = titles.first().map(String::as_str).unwrap_or("");
            let first_lbl = gtk::Label::new(Some(first));
            first_lbl.add_css_class("decal-mini-card-label");
            first_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
            first_lbl.set_max_width_chars(if compact { 9 } else { 13 });
            let dots_lbl = gtk::Label::new(Some("..."));
            dots_lbl.add_css_class("decal-mini-card-label");
            title_row.append(&first_lbl);
            title_row.append(&dots_lbl);

            (icon.upcast(), title_row.upcast(), titles.join("\n"), None)
        }
    };
    card.set_tooltip_text(Some(&tooltip));
    card.append(&icon_widget);
    card.append(&title_widget);

    let Some(badge) = kind_badge else {
        return card.upcast();
    };
    let overlay = gtk::Overlay::new();
    overlay.set_halign(gtk::Align::Center);
    overlay.set_valign(gtk::Align::Center);
    overlay.set_child(Some(&card));
    let tab = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tab.set_widget_name("decal-mini-kind-tab");
    tab.add_css_class("decal-mini-kind-tab");
    tab.set_halign(gtk::Align::Start);
    tab.set_valign(gtk::Align::Start);
    tab.set_can_target(false);
    tab.append(&badge);
    overlay.add_overlay(&tab);
    overlay.upcast()
}

fn build_direction_cards(
    from: &DecalSide,
    to: &DecalSide,
    compact: bool,
) -> (gtk::Box, gtk::Label) {
    let row = gtk::Box::new(
        gtk::Orientation::Horizontal,
        if compact { 8 } else { 14 },
    );
    row.set_widget_name("decal-direction-cards");
    row.add_css_class("decal-direction-cards");
    row.set_halign(gtk::Align::Center);

    let arrow_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    arrow_col.set_size_request(if compact { 38 } else { 58 }, -1);
    arrow_col.set_halign(gtk::Align::Center);
    arrow_col.set_valign(gtk::Align::Center);

    let arrow = gtk::Label::new(Some("→"));
    arrow.add_css_class("decal-arrow-glyph");
    arrow.set_halign(gtk::Align::Center);

    let count_lbl = gtk::Label::new(None);
    count_lbl.set_widget_name("decal-selected-count");
    count_lbl.add_css_class("decal-arrow-count");
    count_lbl.set_halign(gtk::Align::Center);

    arrow_col.append(&arrow);
    arrow_col.append(&count_lbl);

    row.append(&build_mini_card(from, compact));
    row.append(&arrow_col);
    row.append(&build_mini_card(to, compact));
    (row, count_lbl)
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

fn make_tag_toggle(idx: usize, entry: &DecalEntry) -> gtk::ToggleButton {
    let (key, val, tip) = entry_button_parts(entry);
    let full_text = format!("{key}:{val}");
    let probe = gtk::Label::new(Some(&full_text));
    let (_, full_width, _, _) = probe.measure(gtk::Orientation::Horizontal, -1);

    let btn = gtk::ToggleButton::new();
    btn.set_widget_name(&format!("decal-tag-btn-{idx}"));
    btn.add_css_class("decal-type-toggle");
    btn.set_tooltip_text(Some(&tip));

    if full_width > MAX_TAG_BUTTON_CONTENT_WIDTH {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        content.set_halign(gtk::Align::Center);
        content.set_valign(gtk::Align::Center);
        let prefix = gtk::Label::new(Some(&format!("{key}:")));
        content.append(&prefix);
        content.append(&label_identicon_widget(&val));
        btn.set_child(Some(&content));
    } else {
        btn.set_child(Some(&probe));
    }
    btn
}

fn make_type_toggle(
    key: &str,
    text: &str,
    tooltip: &str,
) -> (gtk::ToggleButton, gtk::Label) {
    let label = gtk::Label::new(Some(text));
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label.set_max_width_chars(24);
    let btn = gtk::ToggleButton::new();
    btn.set_widget_name(&format!("decal-type-btn-{key}"));
    btn.add_css_class("decal-type-toggle");
    btn.set_child(Some(&label));
    btn.set_tooltip_text(Some(tooltip));
    (btn, label)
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
    buttons_stack: gtk::Stack,
    tag_btns: RefCell<Vec<gtk::ToggleButton>>,
    type_btns: RefCell<Vec<(gtk::ToggleButton, gtk::Label)>>,
    selected: RefCell<Vec<bool>>,
    query_entry: gtk::Entry,
    error_lbl: gtk::Label,
    count_lbl: gtk::Label,
    current_query: Rc<RefCell<String>>,
    valid: Rc<Cell<bool>>,
    syncing: Cell<bool>,
    modal: Option<Modal>,
}

impl SyncState {
    fn sync_buttons(&self, selected: &[bool]) {
        for (&on, btn) in selected.iter().zip(self.tag_btns.borrow().iter()) {
            btn.set_active(on);
            btn.remove_css_class("decal-type-toggle-partial");
        }
        for (group, (btn, lbl)) in
            self.groups.iter().zip(self.type_btns.borrow().iter())
        {
            let total = group.entry_indices.len();
            let on_count =
                group.entry_indices.iter().filter(|&&i| selected[i]).count();
            btn.set_active(on_count > 0);
            lbl.set_text(&format_group_label(
                &group.base_label,
                on_count,
                total,
            ));
            set_class(
                btn,
                "decal-type-toggle-partial",
                on_count > 0 && on_count < total,
            );
        }
    }

    fn refresh_ui(&self, selected: &[bool], is_valid: bool, err: Option<&str>) {
        self.sync_buttons(selected);
        let checked_count = selected.iter().filter(|&&v| v).count();
        self.count_lbl
            .set_text(&format!("{checked_count} / {}", self.entries.len()));
        self.valid.set(is_valid);
        if let Some(modal) = &self.modal {
            modal.set_primary_sensitive(is_valid);
        }
        set_class(&self.query_entry, "decal-query-entry-error", err.is_some());
        match err {
            Some(msg) => {
                self.error_lbl.set_text(msg);
                self.error_lbl.set_tooltip_text(Some(msg));
            }
            None => {
                self.error_lbl.set_text("");
                self.error_lbl.set_tooltip_text(None);
            }
        }
    }

    fn apply_selection_and_query(&self) {
        let selected = self.selected.borrow().clone();
        let checked_count = selected.iter().filter(|&&v| v).count();
        let query = build_type_query_from_selection(&self.entries, &selected);
        *self.current_query.borrow_mut() = query.clone();
        self.query_entry.set_text(&query);
        let err = (checked_count == 0)
            .then_some("コピーするタグを 1 つ以上選択してください");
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
        let raw = self.query_entry.text().to_string();
        let trimmed = raw.trim().to_string();
        *self.current_query.borrow_mut() = trimmed.clone();
        if trimmed.is_empty() {
            let cleared = vec![false; self.entries.len()];
            *self.selected.borrow_mut() = cleared.clone();
            self.refresh_ui(
                &cleared,
                false,
                Some("コピーするタグを 1 つ以上選択してください"),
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
            let btn = make_tag_toggle(idx, entry);
            let st = self.clone();
            btn.connect_toggled(move |b| {
                st.toggle_entry(idx, b.is_active());
            });
            if entry.is_special {
                tag_special.append(&btn);
            } else {
                tag_normal.append(&btn);
            }
            tag_btns.push(btn);
        }
        append_button_sections(
            &tag_box,
            &tag_normal,
            &tag_special,
            tag_has_normal,
            tag_has_special,
        );
        self.tag_btns.replace(tag_btns);
        self.buttons_stack.add_named(&tag_box, Some("tag"));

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
            let (btn, lbl) =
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
            type_btns.push((btn, lbl));
        }
        append_button_sections(
            &type_box,
            &type_normal,
            &type_special,
            type_has_normal,
            type_has_special,
        );
        self.type_btns.replace(type_btns);
        self.buttons_stack.add_named(&type_box, Some("type"));
        self.buttons_stack
            .set_visible_child_name(mode_stack_name(self.mode.get()));
    }
}

fn build_decal_modal_form_inner(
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
        buttons_stack,
        tag_btns: RefCell::new(Vec::new()),
        type_btns: RefCell::new(Vec::new()),
        selected: RefCell::new(initial_selected),
        query_entry: query_entry.clone(),
        error_lbl,
        count_lbl,
        current_query: current_query.clone(),
        valid: valid.clone(),
        syncing: Cell::new(true),
        modal: modal.cloned(),
    });
    state.init_button_pages();
    state.apply_selection_and_query();
    state.syncing.set(false);

    let st_mode = state.clone();
    mode_toggle.connect_toggled(move |b| {
        let next = if b.is_active() {
            ViewMode::Type
        } else {
            ViewMode::Tag
        };
        let name = mode_stack_name(next);
        icon_stack.set_visible_child_name(name);
        label_stack.set_visible_child_name(name);
        st_mode.mode.set(next);
        st_mode.buttons_stack.set_visible_child_name(name);
    });
    let st_sel = state.clone();
    select_all.connect_clicked(move |_| st_sel.set_all(true));
    let st_desel = state.clone();
    deselect_all.connect_clicked(move |_| st_desel.set_all(false));

    let st_q = state.clone();
    query_entry.connect_changed(move |_| st_q.sync_from_query());
    if let Some(modal) = modal {
        let modal_ok = modal.clone();
        query_entry.connect_activate(move |_| modal_ok.submit(0));

        let (modal_map, valid_map) = (modal.clone(), valid.clone());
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirDropChoice {
    Move,
    Copy { inherit_tags: bool },
    Decal(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DirDropPage {
    Choose,
    File,
    Decal,
}

pub struct DirDropModalForm {
    pub root: gtk::Box,
    active_page: Rc<Cell<DirDropPage>>,
    copy_mode: Rc<Cell<bool>>,
    inherit_tags: Rc<Cell<bool>>,
    decal_form: Option<DecalDialogForm>,
}

impl DirDropModalForm {
    pub fn resolve_choice(&self) -> Result<Option<DirDropChoice>, String> {
        match self.active_page.get() {
            DirDropPage::Choose => Ok(None),
            DirDropPage::File if self.copy_mode.get() => {
                Ok(Some(DirDropChoice::Copy {
                    inherit_tags: self.inherit_tags.get(),
                }))
            }
            DirDropPage::File => Ok(Some(DirDropChoice::Move)),
            DirDropPage::Decal => {
                let Some(form) = &self.decal_form else {
                    return Err("コピー可能なタグがありません".into());
                };
                Ok(Some(DirDropChoice::Decal(form.effective_query()?)))
            }
        }
    }
}

fn build_dir_drop_header(
    back_name: &str,
    title: &str,
) -> (gtk::CenterBox, gtk::Button) {
    let header = gtk::CenterBox::new();
    let back_btn = gtk::Button::with_label("← 戻る");
    back_btn.set_widget_name(back_name);
    back_btn.add_css_class("dir-drop-back-btn");
    back_btn.set_halign(gtk::Align::Start);
    back_btn.set_valign(gtk::Align::Center);

    let title_lbl = gtk::Label::new(Some(title));
    title_lbl.add_css_class("decal-title");
    title_lbl.set_halign(gtk::Align::Center);
    title_lbl.set_valign(gtk::Align::Center);

    header.set_start_widget(Some(&back_btn));
    header.set_center_widget(Some(&title_lbl));
    (header, back_btn)
}

fn disable_preview_interaction(widget: &gtk::Widget) {
    widget.set_can_target(false);
    widget.set_focusable(false);
    let mut child = widget.first_child();
    while let Some(next) = child {
        disable_preview_interaction(&next);
        child = next.next_sibling();
    }
}

fn build_passive_actions_row(confirm_label: &str) -> gtk::Box {
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    actions.add_css_class("modal-actions-row");
    actions.set_halign(gtk::Align::Center);

    let cancel_btn = gtk::Button::with_label("キャンセル");
    cancel_btn.add_css_class("modal-cancel-btn");
    actions.append(&cancel_btn);

    let confirm_btn = gtk::Button::with_label(confirm_label);
    confirm_btn.add_css_class("modal-confirm-btn");
    actions.append(&confirm_btn);
    actions
}

fn attach_disabled_op_hint(
    btn: &gtk::ToggleButton,
    hint_lbl: &gtk::Label,
    msg: &'static str,
) {
    btn.add_css_class("dir-drop-op-disabled");
    btn.set_tooltip_text(Some(msg));
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let hint_cb = hint_lbl.clone();
    click.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        hint_cb.set_text(msg);
    });
    btn.add_controller(click);
}

fn build_file_card_content(
    from: &DecalSide,
    to: &DecalSide,
    analysis: &DirDropAnalysis,
    compact: bool,
    interactive: bool,
) -> (
    gtk::Box,
    gtk::ToggleButton,
    gtk::ToggleButton,
    gtk::CheckButton,
    gtk::Label,
) {
    let body =
        gtk::Box::new(gtk::Orientation::Vertical, if compact { 8 } else { 10 });
    let (dir_cards, count_lbl) = build_direction_cards(from, to, compact);
    count_lbl.set_visible(false);
    body.append(&dir_cards);

    let dest_lbl =
        gtk::Label::new(Some(&analysis.dest_dir.display().to_string()));
    dest_lbl.add_css_class("dir-drop-dest-path");
    dest_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
    dest_lbl.set_max_width_chars(if compact { 30 } else { 46 });
    dest_lbl.set_halign(gtk::Align::Center);
    dest_lbl.set_tooltip_text(Some(&analysis.dest_dir.display().to_string()));
    body.append(&dest_lbl);

    let op_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    op_row.set_halign(gtk::Align::Center);
    let move_btn = gtk::ToggleButton::with_label("移動");
    move_btn.add_css_class("decal-type-toggle");
    let copy_btn = gtk::ToggleButton::with_label("コピー");
    copy_btn.add_css_class("decal-type-toggle");
    copy_btn.set_group(Some(&move_btn));
    if interactive {
        move_btn.set_widget_name("dir-drop-op-move");
        copy_btn.set_widget_name("dir-drop-op-copy");
    }
    op_row.append(&move_btn);
    op_row.append(&copy_btn);
    body.append(&op_row);

    let inherit_check = gtk::CheckButton::with_label("タグを引き継ぐ");
    if interactive {
        inherit_check.set_widget_name("dir-drop-inherit-tags");
    }
    inherit_check.set_halign(gtk::Align::Center);
    inherit_check.set_active(true);
    body.append(&inherit_check);

    if analysis.skipped_non_file_count > 0 {
        let note = gtk::Label::new(Some(&format!(
            "※ 実ファイルのない {} 件は対象外",
            analysis.skipped_non_file_count
        )));
        note.add_css_class("dir-drop-dest-path");
        note.set_halign(gtk::Align::Center);
        body.append(&note);
    }

    let hint_lbl = gtk::Label::new(Some(""));
    if interactive {
        hint_lbl.set_widget_name("dir-drop-file-hint");
    }
    hint_lbl.add_css_class("dir-drop-hint-label");
    hint_lbl.set_halign(gtk::Align::Center);
    hint_lbl.set_ellipsize(pango::EllipsizeMode::End);
    hint_lbl.set_max_width_chars(if compact { 30 } else { 46 });
    body.append(&hint_lbl);

    let can_move = analysis.can_move();
    let can_copy = analysis.can_copy();
    if !can_move {
        if interactive {
            attach_disabled_op_hint(
                &move_btn,
                &hint_lbl,
                "すでにこのフォルダ内にあります",
            );
        } else {
            move_btn.add_css_class("dir-drop-op-disabled");
        }
    }
    if !can_copy {
        if interactive {
            attach_disabled_op_hint(
                &copy_btn,
                &hint_lbl,
                "このアイテムはコピーできません",
            );
        } else {
            copy_btn.add_css_class("dir-drop-op-disabled");
        }
    }
    let initial_copy = !can_move;
    move_btn.set_active(!initial_copy);
    copy_btn.set_active(initial_copy);
    inherit_check.set_sensitive(initial_copy);
    inherit_check.set_opacity(if initial_copy { 1.0 } else { 0.35 });

    (body, move_btn, copy_btn, inherit_check, hint_lbl)
}

fn build_standalone_preview_column(
    outer_title: &str,
    btn_name: &str,
    inner: &gtk::Box,
) -> (gtk::Box, gtk::Button) {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.set_halign(gtk::Align::Fill);
    col.set_valign(gtk::Align::Fill);

    let heading = gtk::Label::new(Some(outer_title));
    heading.add_css_class("dir-drop-outer-title");
    heading.set_halign(gtk::Align::Center);
    col.append(&heading);

    let btn = gtk::Button::new();
    btn.set_widget_name(btn_name);
    btn.add_css_class("dir-drop-standalone-card");
    btn.add_css_class("dir-drop-preview-card");
    btn.set_size_request(308, -1);
    btn.set_vexpand(true);
    btn.set_valign(gtk::Align::Fill);

    inner.set_halign(gtk::Align::Fill);
    inner.set_valign(gtk::Align::Fill);
    inner.set_vexpand(true);
    disable_preview_interaction(inner.upcast_ref());
    btn.set_child(Some(inner));
    col.append(&btn);
    (col, btn)
}

fn build_dir_actions_row(
    confirm_name: &str,
    confirm_label: &str,
    modal: &Modal,
) -> (gtk::Box, gtk::Button) {
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    actions.add_css_class("modal-actions-row");
    actions.set_halign(gtk::Align::Center);

    let cancel_btn = gtk::Button::with_label("キャンセル");
    cancel_btn.set_widget_name("modal-cancel-btn");
    cancel_btn.add_css_class("modal-cancel-btn");
    let modal_cancel = modal.clone();
    cancel_btn.connect_clicked(move |_| modal_cancel.cancel());
    actions.append(&cancel_btn);

    let confirm_btn = gtk::Button::with_label(confirm_label);
    confirm_btn.set_widget_name(confirm_name);
    confirm_btn.add_css_class("modal-confirm-btn");
    let modal_ok = modal.clone();
    confirm_btn.connect_clicked(move |_| modal_ok.submit(0));
    actions.append(&confirm_btn);
    (actions, confirm_btn)
}

fn build_dir_drop_file_page(
    from: &DecalSide,
    to: &DecalSide,
    analysis: &DirDropAnalysis,
    modal: &Modal,
    copy_mode: &Rc<Cell<bool>>,
    inherit_tags: &Rc<Cell<bool>>,
) -> (gtk::Box, gtk::Button, gtk::Button) {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let (header, back_btn) = build_dir_drop_header(
        "dir-drop-file-back-btn",
        "ファイルを移動 / コピー",
    );
    page.append(&header);

    let (body, move_btn, copy_btn, inherit_check, hint_lbl) =
        build_file_card_content(from, to, analysis, false, true);
    page.append(&body);

    let (actions, confirm_btn) =
        build_dir_actions_row("dir-drop-file-confirm-btn", "移動", modal);
    page.append(&actions);

    let can_move = analysis.can_move();
    let can_copy = analysis.can_copy();
    let initial_copy = !can_move;
    copy_mode.set(initial_copy);

    let sync_file_ui = {
        let (copy_mode, inherit_check, confirm_btn, hint_lbl) = (
            copy_mode.clone(),
            inherit_check.clone(),
            confirm_btn.clone(),
            hint_lbl.clone(),
        );
        move |is_copy: bool| {
            copy_mode.set(is_copy);
            inherit_check.set_sensitive(is_copy);
            inherit_check.set_opacity(if is_copy { 1.0 } else { 0.35 });
            confirm_btn.set_label(if is_copy { "コピー" } else { "移動" });
            confirm_btn.set_sensitive(if is_copy {
                can_copy
            } else {
                can_move
            });
            hint_lbl.set_text("");
        }
    };
    sync_file_ui(initial_copy);

    let (sync_move, copy_restore, hint_move) =
        (sync_file_ui.clone(), copy_btn.clone(), hint_lbl.clone());
    move_btn.connect_toggled(move |b| {
        if !b.is_active() {
            return;
        }
        if !can_move {
            copy_restore.set_active(true);
            hint_move.set_text("すでにこのフォルダ内にあります");
            return;
        }
        sync_move(false);
    });
    let (move_restore, hint_copy) = (move_btn.clone(), hint_lbl.clone());
    copy_btn.connect_toggled(move |b| {
        if !b.is_active() {
            return;
        }
        if !can_copy {
            move_restore.set_active(true);
            hint_copy.set_text("このアイテムはコピーできません");
            return;
        }
        sync_file_ui(true);
    });
    let (inherit_ref, hint_inh) = (inherit_tags.clone(), hint_lbl);
    inherit_check.connect_toggled(move |c| {
        inherit_ref.set(c.is_active());
        hint_inh.set_text("");
    });

    (page, back_btn, confirm_btn)
}

/// Build two independent floating preview cards (Left: Decal, Right: File
/// Move/Copy) directly on the dimmed backdrop, switching into full editable
/// pages with a top-left Back button.
pub fn build_dir_drop_modal_form(
    make_sides: impl Fn() -> (DecalSide, DecalSide),
    analysis: &DirDropAnalysis,
    decal_entries: &[DecalEntry],
    modal: &Modal,
) -> DirDropModalForm {
    modal.set_bare_card(true);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let stack = gtk::Stack::new();
    stack.set_widget_name("dir-drop-stack");
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_hhomogeneous(false);
    stack.set_vhomogeneous(false);

    let active_page = Rc::new(Cell::new(DirDropPage::Choose));
    let copy_mode = Rc::new(Cell::new(!analysis.can_move()));
    let inherit_tags = Rc::new(Cell::new(true));

    // Page 1: Independent miniature Decal (left) and Path (right) cards.
    let choose_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    choose_page.set_halign(gtk::Align::Center);
    choose_page.set_valign(gtk::Align::Center);

    let choices_row = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    choices_row.set_homogeneous(true);
    choices_row.set_halign(gtk::Align::Center);
    choices_row.set_valign(gtk::Align::Center);

    let decal_inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let decal_in_title = gtk::Label::new(Some("タグのコピー"));
    decal_in_title.add_css_class("decal-title");
    decal_in_title.set_halign(gtk::Align::Center);
    decal_inner.append(&decal_in_title);
    let empty_decal_hint = if !decal_entries.is_empty() {
        let (p_from, p_to) = make_sides();
        let preview = build_decal_modal_form_inner(
            &p_from,
            &p_to,
            decal_entries,
            None,
            true,
        );
        preview.root.set_vexpand(true);
        preview.root.set_valign(gtk::Align::Start);
        decal_inner.append(&preview.root);
        decal_inner.append(&build_passive_actions_row("コピー"));
        None
    } else {
        let empty = gtk::Label::new(Some("コピー可能なタグがありません"));
        empty.add_css_class("dir-drop-dest-path");
        empty.set_halign(gtk::Align::Center);
        empty.set_vexpand(true);
        empty.set_valign(gtk::Align::Center);
        decal_inner.append(&empty);
        let hint = gtk::Label::new(Some(""));
        hint.set_widget_name("dir-drop-decal-empty-hint");
        hint.add_css_class("dir-drop-hint-label");
        hint.set_halign(gtk::Align::Center);
        decal_inner.append(&hint);
        Some(hint)
    };
    let (left_col, decal_card) = build_standalone_preview_column(
        "タグのコピー",
        "dir-drop-choose-decal",
        &decal_inner,
    );
    if let Some(hint) = empty_decal_hint {
        decal_card.add_css_class("dir-drop-card-disabled");
        decal_card.set_tooltip_text(Some("コピー可能なタグがありません"));
        decal_card.connect_clicked(move |_| {
            hint.set_text("コピー可能なタグがありません");
        });
    }

    let file_inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let file_in_title = gtk::Label::new(Some("ファイルを移動 / コピー"));
    file_in_title.add_css_class("decal-title");
    file_in_title.set_halign(gtk::Align::Center);
    file_inner.append(&file_in_title);
    let (pf_from, pf_to) = make_sides();
    let (pf_body, _, _, _, _) =
        build_file_card_content(&pf_from, &pf_to, analysis, true, false);
    pf_body.set_vexpand(true);
    pf_body.set_valign(gtk::Align::Start);
    file_inner.append(&pf_body);
    let confirm_text = if analysis.can_move() {
        "移動"
    } else {
        "コピー"
    };
    file_inner.append(&build_passive_actions_row(confirm_text));
    let (right_col, file_card) = build_standalone_preview_column(
        "ファイルを移動 / コピー",
        "dir-drop-choose-file",
        &file_inner,
    );

    let title_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
    title_group.add_widget(&decal_in_title);
    title_group.add_widget(&file_in_title);

    choices_row.append(&left_col);
    choices_row.append(&right_col);
    choose_page.append(&choices_row);
    stack.add_named(&choose_page, Some("choose"));

    // Page 2: File Move / Copy.
    let (file_from, file_to) = make_sides();
    let (file_page, file_back, file_confirm) = build_dir_drop_file_page(
        &file_from,
        &file_to,
        analysis,
        modal,
        &copy_mode,
        &inherit_tags,
    );
    stack.add_named(&file_page, Some("file"));

    // Page 3: Embedded Decal form (only when transferable tags exist).
    let decal_form = if !decal_entries.is_empty() {
        let (decal_from, decal_to) = make_sides();
        let form = build_decal_modal_form(
            &decal_from,
            &decal_to,
            decal_entries,
            modal,
        );
        let decal_page = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let (header, back_btn) =
            build_dir_drop_header("dir-drop-decal-back-btn", "タグのコピー");
        let (actions, confirm_btn) = build_dir_actions_row(
            "dir-drop-decal-confirm-btn",
            "コピー",
            modal,
        );
        decal_page.append(&header);
        decal_page.append(&form.root);
        decal_page.append(&actions);
        stack.add_named(&decal_page, Some("decal"));

        let (st_back, page_back, modal_back) =
            (stack.clone(), active_page.clone(), modal.clone());
        back_btn.connect_clicked(move |_| {
            page_back.set(DirDropPage::Choose);
            modal_back.set_primary_button(None);
            modal_back.set_bare_card(true);
            st_back.set_visible_child_name("choose");
        });

        let (st_open, page_open, modal_open, btn_open, valid_open) = (
            stack.clone(),
            active_page.clone(),
            modal.clone(),
            confirm_btn,
            form.valid.clone(),
        );
        decal_card.connect_clicked(move |_| {
            page_open.set(DirDropPage::Decal);
            modal_open.set_bare_card(false);
            modal_open.set_primary_button(Some(btn_open.clone()));
            modal_open.set_primary_sensitive(valid_open.get());
            st_open.set_visible_child_name("decal");
        });
        Some(form)
    } else {
        None
    };

    let (st_fb, page_fb, modal_fb) =
        (stack.clone(), active_page.clone(), modal.clone());
    file_back.connect_clicked(move |_| {
        page_fb.set(DirDropPage::Choose);
        modal_fb.set_primary_button(None);
        modal_fb.set_bare_card(true);
        st_fb.set_visible_child_name("choose");
    });

    let (st_fo, page_fo, modal_fo, btn_fo) = (
        stack.clone(),
        active_page.clone(),
        modal.clone(),
        file_confirm,
    );
    file_card.connect_clicked(move |_| {
        page_fo.set(DirDropPage::File);
        modal_fo.set_bare_card(false);
        modal_fo.set_primary_button(Some(btn_fo.clone()));
        st_fo.set_visible_child_name("file");
        btn_fo.grab_focus();
    });

    stack.set_visible_child_name("choose");
    root.append(&stack);

    DirDropModalForm {
        root,
        active_page,
        copy_mode,
        inherit_tags,
        decal_form,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttfm::types::{ItemId, SType};
    use ttfm::TypedTag;

    #[test]
    fn group_decal_entries_and_labels_group_by_type_and_format_counts() {
        let entries = vec![
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "a")),
                display: "project:a".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::Tag(TypedTag::new("project", "b")),
                display: "project:b".into(),
                explicit_only: false,
                is_special: false,
            },
            DecalEntry {
                kind: DecalEntryKind::FileLink {
                    source_id: ItemId::Stored(1),
                    display: "cat.png".into(),
                    source_type: SType::Path,
                    source_path: "/tmp/cat.png".into(),
                },
                display: "filelink:cat.png (TypeQuery: path:)".into(),
                explicit_only: false,
                is_special: true,
            },
            DecalEntry {
                kind: DecalEntryKind::FileLink {
                    source_id: ItemId::Stored(2),
                    display: "note.md".into(),
                    source_type: SType::Itemfile,
                    source_path: "/tmp/note.md".into(),
                },
                display: "filelink:note.md (TypeQuery: itemfile:)".into(),
                explicit_only: false,
                is_special: true,
            },
            DecalEntry {
                kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "cat")),
                display: "name:cat (明示指定時のみ)".into(),
                explicit_only: true,
                is_special: true,
            },
        ];
        let groups = group_decal_entries(&entries);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].key, "project");
        assert_eq!(groups[0].entry_indices, vec![0, 1]);
        assert!(!groups[0].is_special);
        assert_eq!(groups[1].key, "filelink");
        assert_eq!(groups[1].base_label, "filelink:");
        assert_eq!(groups[1].entry_indices, vec![2, 3]);
        assert!(groups[1].is_special);
        assert_eq!(groups[2].key, "name");
        assert_eq!(groups[2].base_label, "name:");
        assert!(groups[2].is_special);

        assert_eq!(format_group_label("status:", 1, 1), "status:");
        assert_eq!(format_group_label("project:", 2, 2), "project: (2)");
        assert_eq!(format_group_label("project:", 0, 2), "project: (2)");
        assert_eq!(format_group_label("project:", 1, 2), "project: (1/2)");
    }

    #[test]
    fn decal_modal_handles_only_explicit_name_entry_initially_disabled() {
        crate::on_gtk_thread(|| {
            let entries = vec![DecalEntry {
                kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "a.txt")),
                display: "name:a.txt (明示指定時のみ)".into(),
                explicit_only: true,
                is_special: true,
            }];
            let overlay = gtk::Overlay::new();
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let modal = Modal::new(&overlay, &header);
            let from =
                DecalSide::single_icon("a.txt", "text-x-generic-symbolic");
            let to = DecalSide::single_icon("b.txt", "text-x-generic-symbolic");
            let form = build_decal_modal_form(&from, &to, &entries, &modal);
            assert!(!form.is_submittable());
            assert!(form.effective_query().is_err());

            let all = crate::widget_descendants(form.root.upcast_ref());
            assert!(!all
                .iter()
                .any(|w| w.widget_name() == "decal-special-sep"));
            let select_all = all
                .iter()
                .find(|w| w.widget_name() == "decal-select-all")
                .unwrap();
            assert!(!select_all.is_sensitive());
            let btn = all
                .into_iter()
                .find(|w| w.widget_name() == "decal-tag-btn-0")
                .and_then(|w| w.downcast::<gtk::ToggleButton>().ok())
                .unwrap();
            assert!(!btn.is_active());
            btn.set_active(true);
            assert!(form.is_submittable());
            assert_eq!(form.effective_query().unwrap(), "name:");
        });
    }
}
