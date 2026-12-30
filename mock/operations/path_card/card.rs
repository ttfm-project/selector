use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;
use ttfm::edit::confirm::TargetConflict;

use super::env::PathEnv;
use super::path_parts::{
    apply_relocate_tags_to_parts, can_enable_serial_for, common_parts_of,
    default_serial_sep, display_basename, display_parent, format_dir_on_commit,
    format_drv_on_commit, format_ext_on_commit, format_multi_serial_stem,
    format_part_placeholder, has_windows_drive_prefix, is_absolute_path,
    join_path, multi_card_sub_label, split_filename, split_path_with_mounts,
    PathParts,
};
use super::preflight::{
    build_multi_preview, build_path_card_plan, checklist_row_order,
    compute_auto_card_width, compute_resized_card_width, evaluate_preflight,
    format_multi_tooltip, jump_target_source_indices, multi_skip_only_label,
    multi_to_card_display, next_jump_index, next_serial_path,
    plan_multi_display_rows, should_default_serial_on,
    should_use_single_line_multi, single_conflict_error_label,
    single_conflict_overwrite_label, warning_fields_for_to, ChecklistRowKind,
    ConsentState, EditSide, ErrorField, JumpCategory, MultiDisplayEntry,
    MultiItemOutcome, MultiPreviewRow, PreflightInput, PreflightState,
    WarnFields, CARD_MIN_WIDTH,
};
use super::widgets::{
    build_header, build_mini_card, build_part_row, make_jump_btn,
    make_part_entry, CheckSlot, ConflictSlot, DirCompletion, FloatingMenu,
    InlineChoiceRow, InteractiveCheckRow, MiniCard, PassiveCheckRow,
    WrappingEntry,
};
use super::{
    InitialFocus, OpKind, PathCardPlan, PathCardRequest, PathConflictChoice,
    PathReplacedChoice, PathSourceItem, SerialSep,
};
use crate::kit::overlay::{Modal, WeakModal};
use crate::kit::{clear, set_class};

struct MultiRowWidget {
    source_idx: usize,
    root: gtk::Box,
    body: gtk::Box,
    from_slot: gtk::Box,
    to_slot: gtk::Box,
    single_line: bool,
    from_lbl: gtk::Label,
    from_entry: WrappingEntry,
    to_lbl: gtk::Label,
    to_entry: WrappingEntry,
    arrow: gtk::Label,
    check_btn: gtk::Button,
    check_glyph: gtk::Label,
}

impl MultiRowWidget {
    fn new(
        row: &MultiPreviewRow,
        single_line: bool,
        from_col_group: &gtk::SizeGroup,
        to_col_group: &gtk::SizeGroup,
    ) -> Self {
        let from_lbl = gtk::Label::new(Some(&row.from));
        from_lbl.add_css_class("path-multi-preview");
        from_lbl.set_halign(gtk::Align::Start);
        from_lbl.set_xalign(0.0);
        from_lbl.set_hexpand(!single_line);
        from_lbl.set_ellipsize(if single_line {
            pango::EllipsizeMode::Middle
        } else {
            pango::EllipsizeMode::None
        });
        from_lbl.set_wrap(!single_line);
        from_lbl.set_wrap_mode(pango::WrapMode::Char);

        let from_entry = WrappingEntry::new("path-multi-entry");
        from_entry.set_text(&row.from);

        let from_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        from_slot.set_halign(gtk::Align::Fill);
        from_slot.set_hexpand(!single_line);
        from_slot.append(&from_lbl);
        from_slot.append(&from_entry.view);

        let to_lbl = gtk::Label::new(Some(&row.to));
        to_lbl.add_css_class("path-multi-preview");
        to_lbl.set_halign(gtk::Align::Start);
        to_lbl.set_xalign(0.0);
        to_lbl.set_hexpand(!single_line);
        to_lbl.set_ellipsize(if single_line {
            pango::EllipsizeMode::Middle
        } else {
            pango::EllipsizeMode::None
        });
        to_lbl.set_wrap(!single_line);
        to_lbl.set_wrap_mode(pango::WrapMode::Char);

        let to_entry = WrappingEntry::new("path-multi-entry");
        to_entry.set_text(&row.to);

        let to_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        to_slot.set_halign(gtk::Align::Fill);
        to_slot.set_hexpand(true);
        to_slot.append(&to_lbl);
        to_slot.append(&to_entry.view);

        let arrow = gtk::Label::new(Some("→"));
        arrow.add_css_class("path-full-arrow");
        arrow.set_xalign(0.5);
        arrow.set_valign(gtk::Align::Center);

        let body = if single_line {
            from_col_group.add_widget(&from_lbl);
            to_col_group.add_widget(&to_lbl);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.set_hexpand(true);
            line.set_halign(gtk::Align::Fill);
            line.append(&from_slot);
            line.append(&arrow);
            line.append(&to_slot);
            line
        } else {
            let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
            col.set_hexpand(true);
            col.set_halign(gtk::Align::Fill);

            let from_tag = gtk::Label::new(Some("From"));
            from_tag.add_css_class("path-full-tag");
            from_tag.set_valign(gtk::Align::Center);
            let from_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            from_line.set_margin_start(4);
            from_line.append(&from_tag);
            from_line.append(&from_slot);

            let to_tag = gtk::Label::new(Some("To"));
            to_tag.add_css_class("path-full-tag");
            to_tag.set_valign(gtk::Align::Center);
            let to_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            to_line.set_margin_start(8);
            to_line.append(&arrow);
            to_line.append(&to_tag);
            to_line.append(&to_slot);

            col.append(&from_line);
            col.append(&to_line);
            col
        };

        let sep = gtk::Separator::new(gtk::Orientation::Vertical);
        sep.add_css_class("path-multi-sep");
        sep.set_valign(gtk::Align::Fill);

        let check_glyph = gtk::Label::new(None);
        check_glyph.add_css_class("path-multi-check-box");
        check_glyph.set_size_request(14, 14);
        check_glyph.set_halign(gtk::Align::Center);
        check_glyph.set_valign(gtk::Align::Center);
        check_glyph.set_xalign(0.5);
        check_glyph.set_yalign(0.5);

        let check_btn = gtk::Button::new();
        check_btn.add_css_class("path-multi-check");
        check_btn.set_halign(gtk::Align::Center);
        check_btn.set_valign(gtk::Align::Center);
        check_btn.set_cursor_from_name(Some("pointer"));
        check_btn.set_child(Some(&check_glyph));

        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class("path-multi-pair");
        root.append(&body);
        root.append(&sep);
        root.append(&check_btn);

        Self {
            source_idx: row.source_idx,
            root,
            body,
            from_slot,
            to_slot,
            single_line,
            from_lbl,
            from_entry,
            to_lbl,
            to_entry,
            arrow,
            check_btn,
            check_glyph,
        }
    }

    fn sync_row(
        &self,
        row: &MultiPreviewRow,
        side: EditSide,
        skip_active_entry: bool,
        syncing: &Cell<bool>,
    ) {
        self.from_lbl.set_text(&row.from);
        self.to_lbl.set_text(&row.to);
        if self.single_line {
            self.from_slot
                .set_hexpand(side == EditSide::From && !row.from_readonly);
            self.to_slot.set_hexpand(side == EditSide::To);
        }
        let show_from_entry = side == EditSide::From && !row.from_readonly;
        self.from_entry.set_visible(show_from_entry);
        self.from_lbl.set_visible(!show_from_entry);
        self.to_entry.set_visible(side == EditSide::To);
        self.to_lbl.set_visible(side != EditSide::To);
        let row_editable = row.matched && row.included;
        self.from_entry
            .set_sensitive(row_editable && !row.from_readonly);
        self.to_entry.set_sensitive(row_editable);
        self.check_btn.set_sensitive(row.matched);

        let checked = row.matched && row.included;
        self.check_glyph.set_text(if checked { "✓" } else { "" });
        set_class(&self.check_glyph, "path-multi-check-on", checked);

        self.arrow.set_text(if row.same_path { "=" } else { "→" });
        set_class(&self.arrow, "path-full-arrow-same", row.same_path);
        set_class(&self.body, "path-multi-row-dim", row.dim);

        set_class(
            &self.from_entry.view,
            "decal-query-entry-error",
            row.missing_from && checked,
        );
        set_class(&self.to_entry.view, "path-entry-warn", row.warn);
        set_class(
            &self.to_entry.view,
            "decal-query-entry-error",
            row.err && !row.missing_from,
        );

        let prev_sync = syncing.get();
        syncing.set(true);
        if (!skip_active_entry || side != EditSide::From)
            && self.from_entry.text().as_str() != row.from
        {
            self.from_entry.set_text(&row.from);
        }
        if (!skip_active_entry || side != EditSide::To)
            && self.to_entry.text().as_str() != row.to
        {
            self.to_entry.set_text(&row.to);
        }
        syncing.set(prev_sync);
    }
}

pub(super) struct CardState {
    env: Rc<dyn PathEnv>,
    on_refresh: Option<Rc<dyn Fn(&[PathBuf]) -> Result<(), String>>>,
    refreshed_paths: RefCell<Vec<PathBuf>>,
    sources: Vec<PathSourceItem>,
    is_multi: bool,
    dir_only: bool,
    source_is_dir: bool,
    source_is_itemfile: bool,
    source_is_abstract_item: bool,
    all_abstract_items: bool,
    source_paths: RefCell<Vec<String>>,
    source_abstract_flags: Vec<bool>,
    source_display_names: Vec<Option<String>>,
    source_default_filenames: Vec<Option<String>>,
    to_overrides: RefCell<Vec<Option<String>>>,
    row_included: RefCell<Vec<bool>>,
    active_side: Cell<EditSide>,
    op: Cell<OpKind>,
    from_parts: RefCell<PathParts>,
    to_parts: RefCell<PathParts>,
    from_raw: RefCell<String>,
    to_raw: RefCell<String>,
    consent: RefCell<ConsentState>,
    preflight: RefCell<PreflightState>,
    syncing: Cell<bool>,
    inherit_tags: Cell<bool>,
    serial_mode: Cell<bool>,
    serial_sep: Cell<SerialSep>,
    serial_sep_manual: Cell<bool>,
    saved_to_stem: RefCell<Option<String>>,
    initial_focus: InitialFocus,
    initial_width: Cell<i32>,
    modal: WeakModal,
    card_wrap: gtk::Overlay,
    floating_menu: FloatingMenu,
    from_card: MiniCard,
    to_card: MiniCard,
    from_toggle: gtk::ToggleButton,
    to_toggle: gtk::ToggleButton,
    drv_entry: gtk::Entry,
    drv_cand_btn: gtk::Button,
    dir_entry: gtk::Entry,
    dir_completion: DirCompletion,
    stem_entry: gtk::Entry,
    ext_entry: gtk::Entry,
    serial_group: gtk::Box,
    serial_btn: gtk::ToggleButton,
    serial_menu_btn: gtk::Button,
    full_entry: WrappingEntry,
    from_line: gtk::Box,
    to_line: gtk::Box,
    from_full_slot: gtk::Box,
    to_full_slot: gtk::Box,
    from_preview_lbl: gtk::Label,
    to_preview_lbl: gtk::Label,
    full_arrow: gtk::Label,
    multi_area: gtk::Box,
    multi_header_row: gtk::Box,
    multi_common_lbl: gtk::Label,
    multi_all_check: gtk::Button,
    multi_all_glyph: gtk::Label,
    multi_scroll: gtk::ScrolledWindow,
    multi_rows_box: gtk::Box,
    multi_row_widgets: RefCell<Vec<MultiRowWidget>>,
    multi_display_key: RefCell<Vec<MultiDisplayEntry>>,
    multi_common_dir: RefCell<Option<String>>,
    multi_single_line: Cell<bool>,
    editing_multi_row: Cell<Option<usize>>,
    summary_issue_rep_idx: Cell<usize>,
    jump_state: Cell<Option<(JumpCategory, usize)>>,
    checklist_box: gtk::Box,
    skipped_note: Option<gtk::Label>,
    from_row: PassiveCheckRow,
    extra_err_row: PassiveCheckRow,
    conflict_slot: ConflictSlot,
    dir_slot: CheckSlot,
    outside_index_box: gtk::Box,
    outside_index_row: InteractiveCheckRow,
    outside_index_jump_btn: gtk::Button,
    replaced_row: InlineChoiceRow<PathReplacedChoice>,
    inherit_slot: CheckSlot,
    confirm_btn: gtk::Button,
    back_btn: Option<gtk::Button>,
}

/// Built GTK4 Path Card form. Keeps the sole strong `Rc<CardState>` so signal
/// closures using `Weak<CardState>` never form reference cycles.
pub struct PathCardForm {
    pub root: gtk::Overlay,
    state: Rc<CardState>,
}

impl PathCardForm {
    pub fn confirm_btn(&self) -> gtk::Button {
        self.state.confirm_btn.clone()
    }

    pub fn back_btn(&self) -> Option<gtk::Button> {
        self.state.back_btn.clone()
    }

    pub fn initial_width(&self) -> i32 {
        self.state.initial_width.get()
    }

    pub fn initial_focus_widget(&self) -> gtk::Widget {
        match self.state.initial_focus {
            InitialFocus::FullPath => {
                self.state.full_entry.view.clone().upcast()
            }
            InitialFocus::Dir => self.state.dir_entry.clone().upcast(),
            InitialFocus::Stem if !self.state.dir_only => {
                self.state.stem_entry.clone().upcast()
            }
            InitialFocus::Ext if !self.state.dir_only => {
                self.state.ext_entry.clone().upcast()
            }
            InitialFocus::Stem | InitialFocus::Ext => {
                self.state.dir_entry.clone().upcast()
            }
            InitialFocus::Confirm
                if self.state.source_is_abstract_item
                    && self.state.to_parts.borrow().stem.trim().is_empty() =>
            {
                self.state.stem_entry.clone().upcast()
            }
            InitialFocus::Confirm => self.state.confirm_btn.clone().upcast(),
        }
    }

    pub fn resolve_plan(&self) -> Option<PathCardPlan> {
        self.state.commit_part_formatting();
        let pre = self.state.preflight.borrow();
        let consent = self.state.consent.borrow();
        let inherit = self.state.op.get() == OpKind::Move
            || self.state.inherit_tags.get();
        let refresh = self.state.refreshed_paths.borrow().clone();
        build_path_card_plan(
            self.state.op.get(),
            &self.state.sources,
            &self.state.to_raw.borrow(),
            &pre,
            &consent,
            self.state.serial_mode.get(),
            inherit,
            refresh,
        )
    }

    #[cfg(test)]
    pub(super) fn weak_state(&self) -> Weak<CardState> {
        Rc::downgrade(&self.state)
    }

    #[cfg(test)]
    pub(super) fn state_ref(&self) -> &Rc<CardState> {
        &self.state
    }
}

impl CardState {
    fn active_parts(&self) -> PathParts {
        match self.active_side.get() {
            EditSide::From => self.from_parts.borrow().clone(),
            EditSide::To => self.to_parts.borrow().clone(),
        }
    }

    fn active_raw(&self) -> String {
        match self.active_side.get() {
            EditSide::From => self.from_raw.borrow().clone(),
            EditSide::To => self.to_raw.borrow().clone(),
        }
    }

    fn set_active_parts_and_raw(&self, parts: PathParts, raw: String) {
        match self.active_side.get() {
            EditSide::From => {
                self.from_parts.replace(parts);
                self.from_raw.replace(raw);
            }
            EditSide::To => {
                self.to_parts.replace(parts);
                self.to_raw.replace(raw);
            }
        }
    }

    fn load_active_into_entries(&self) {
        let parts = self.active_parts();
        let raw = self.active_raw();
        self.syncing.set(true);
        self.drv_entry.set_text(&parts.drv);
        self.dir_entry.set_text(&parts.dir);
        self.stem_entry.set_text(&parts.stem);
        self.ext_entry.set_text(&parts.ext);
        self.full_entry.set_text(&raw);
        self.syncing.set(false);
    }

    fn refresh_mini_cards(
        &self,
        multi_items: &[MultiItemOutcome],
        conflict_choice: Option<PathConflictChoice>,
    ) {
        let from_raw = self.from_raw.borrow().clone();
        let to_raw = self.to_raw.borrow().clone();
        let sources = self.source_paths.borrow();
        let side = self.active_side.get();

        set_class(
            &self.from_card.frame,
            "path-mini-card-dim",
            side != EditSide::From,
        );
        set_class(
            &self.to_card.frame,
            "path-mini-card-dim",
            side != EditSide::To,
        );

        let from_title = if self.is_multi {
            if self.sources[0].is_abstract_item {
                self.sources[0]
                    .display_name
                    .clone()
                    .unwrap_or_else(|| "item".to_string())
            } else {
                display_basename(&sources[0])
            }
        } else if self.source_is_abstract_item {
            self.sources
                .first()
                .and_then(|s| s.display_name.clone())
                .unwrap_or_else(|| "item".to_string())
        } else {
            display_basename(&from_raw)
        };
        let from_tip = if self.is_multi {
            let labels: Vec<String> = self
                .sources
                .iter()
                .zip(sources.iter())
                .map(|(s, p)| {
                    if s.is_abstract_item {
                        format!(
                            "({})",
                            s.display_name.as_deref().unwrap_or("item")
                        )
                    } else {
                        p.clone()
                    }
                })
                .collect();
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            format_multi_tooltip(&refs, 20)
        } else if self.source_is_abstract_item {
            format!("({from_title})")
        } else {
            from_raw.clone()
        };
        let from_sub = if self.is_multi {
            let real_froms: Vec<String> = self
                .sources
                .iter()
                .zip(sources.iter())
                .filter(|(s, p)| !s.is_abstract_item && !p.is_empty())
                .map(|(_, p)| p.clone())
                .collect();
            if real_froms.is_empty() {
                String::new()
            } else {
                multi_card_sub_label(&real_froms)
            }
        } else if self.source_is_abstract_item {
            String::new()
        } else {
            display_parent(&from_raw, self.dir_only)
        };
        let total_sources = sources.len();
        drop(sources);
        let active_count = if self.is_multi {
            multi_items.iter().filter(|it| it.is_active()).count()
        } else {
            total_sources
        };
        if let Some(badge) = &self.from_card.badge {
            badge.set_text(&active_count.to_string());
        }
        if let Some(badge) = &self.to_card.badge {
            badge.set_text(&active_count.to_string());
        }
        self.from_card.title.set_text(&from_title);
        self.from_card.sub.set_text(&from_sub);
        self.from_card.frame.set_tooltip_text(Some(&from_tip));
        if let Some(icon) = &self.from_card.icon {
            let icon_name = if self.source_is_dir {
                "folder-symbolic"
            } else {
                "text-x-generic-symbolic"
            };
            icon.set_icon_name(Some(icon_name));
        }

        let (to_title, to_tip) = if self.is_multi {
            multi_to_card_display(
                multi_items,
                conflict_choice,
                self.serial_mode.get(),
                &to_raw,
            )
        } else {
            (display_basename(&to_raw), to_raw.clone())
        };
        let to_sub = if self.is_multi {
            let resolved: Vec<String> = multi_items
                .iter()
                .filter(|it| it.is_active())
                .filter_map(|it| {
                    if self.serial_mode.get() {
                        it.serial_to.as_deref().or(it.to.as_deref())
                    } else if conflict_choice
                        == Some(PathConflictChoice::Rename)
                        && it.conflict.is_some()
                    {
                        it.rename_to.as_deref().or(it.to.as_deref())
                    } else {
                        it.to.as_deref()
                    }
                })
                .map(str::to_string)
                .collect();
            if resolved.is_empty() {
                to_raw.clone()
            } else {
                multi_card_sub_label(&resolved)
            }
        } else {
            display_parent(&to_raw, self.dir_only)
        };
        self.to_card.title.set_text(&to_title);
        self.to_card.sub.set_text(&to_sub);
        self.to_card.frame.set_tooltip_text(Some(&to_tip));
        if let Some(icon) = &self.to_card.icon {
            let to_icon = if self.dir_only || self.source_is_dir {
                "folder-symbolic"
            } else {
                "text-x-generic-symbolic"
            };
            icon.set_icon_name(Some(to_icon));
        }
    }

    fn apply_field_styles(
        &self,
        state: &PreflightState,
        consent: &ConsentState,
        to_parts: &PathParts,
    ) {
        let active = self.active_side.get();
        let field = state
            .hard_error
            .as_ref()
            .filter(|e| e.side == active)
            .map(|e| e.field);
        set_class(
            &self.drv_entry,
            "decal-query-entry-error",
            field == Some(ErrorField::Drv),
        );
        set_class(
            &self.dir_entry,
            "decal-query-entry-error",
            field == Some(ErrorField::Dir),
        );
        set_class(
            &self.stem_entry,
            "decal-query-entry-error",
            field == Some(ErrorField::Stem),
        );
        set_class(
            &self.ext_entry,
            "decal-query-entry-error",
            field == Some(ErrorField::Ext),
        );
        let single_irrep = active == EditSide::To
            && !state.is_multi
            && state.conflict_kind.is_some_and(|k| !k.can_overwrite());
        set_class(
            &self.full_entry.view,
            "decal-query-entry-error",
            field == Some(ErrorField::Full) || single_irrep,
        );
        let warn = if active == EditSide::To {
            warning_fields_for_to(state, consent, to_parts)
        } else {
            WarnFields::default()
        };
        set_class(
            &self.drv_entry,
            "path-entry-warn",
            warn.drv && field != Some(ErrorField::Drv),
        );
        set_class(
            &self.dir_entry,
            "path-entry-warn",
            warn.dir && field != Some(ErrorField::Dir),
        );
        set_class(
            &self.full_entry.view,
            "path-entry-warn",
            warn.full && field != Some(ErrorField::Full) && !single_irrep,
        );
    }

    fn resolve_multi_entry_path(&self, typed: &str) -> String {
        if typed.is_empty() || is_absolute_path(typed) {
            return typed.to_string();
        }
        if let Some(prefix) = self.multi_common_dir.borrow().as_deref() {
            return format!("{prefix}{typed}");
        }
        typed.to_string()
    }

    fn on_multi_row_edited(
        self: &Rc<Self>,
        source_idx: usize,
        side: EditSide,
        typed: String,
    ) {
        if self.syncing.get() {
            return;
        }
        self.editing_multi_row.set(Some(source_idx));
        let full = self.resolve_multi_entry_path(&typed);
        match side {
            EditSide::From => {
                if self
                    .source_abstract_flags
                    .get(source_idx)
                    .copied()
                    .unwrap_or(false)
                {
                    return;
                }
                if let Some(slot) =
                    self.source_paths.borrow_mut().get_mut(source_idx)
                {
                    *slot = full;
                }
            }
            EditSide::To => {
                if self.serial_mode.get() {
                    self.serial_mode.set(false);
                    if let Some(orig) = self.saved_to_stem.borrow_mut().take() {
                        let mut parts = self.to_parts.borrow().clone();
                        parts.stem = orig;
                        let raw = join_path(&parts, self.dir_only);
                        self.to_parts.replace(parts);
                        self.to_raw.replace(raw);
                    }
                }
                let mut overrides = self.to_overrides.borrow_mut();
                if source_idx < overrides.len() {
                    overrides[source_idx] = Some(full);
                }
            }
        }
        self.refresh_preflight();
    }

    fn sync_part_placeholders(&self, state: &PreflightState) {
        if !self.is_multi {
            self.drv_entry
                .set_placeholder_text(Some("/ またはマウントポイント"));
            self.dir_entry.set_placeholder_text(None);
            self.stem_entry.set_placeholder_text(None);
            self.ext_entry.set_placeholder_text(None);
            return;
        }
        let mounts = self.env.drv_candidates();
        let serial_mode = self.serial_mode.get();
        let parts_list: Vec<PathParts> = match self.active_side.get() {
            EditSide::From => self
                .source_paths
                .borrow()
                .iter()
                .zip(self.source_abstract_flags.iter())
                .filter(|(p, is_abs)| !**is_abs && !p.is_empty())
                .map(|(p, _)| split_path_with_mounts(p, false, &mounts))
                .collect(),
            EditSide::To => state
                .multi_items
                .iter()
                .filter(|it| it.is_active())
                .filter_map(|it| {
                    if serial_mode {
                        it.serial_to.as_deref().or(it.to.as_deref())
                    } else {
                        it.to.as_deref()
                    }
                })
                .map(|p| split_path_with_mounts(p, false, &mounts))
                .collect(),
        };
        let drvs: Vec<String> =
            parts_list.iter().map(|p| p.drv.clone()).collect();
        let dirs: Vec<String> =
            parts_list.iter().map(|p| p.dir.clone()).collect();
        let stems: Vec<String> =
            parts_list.iter().map(|p| p.stem.clone()).collect();
        let exts: Vec<String> =
            parts_list.iter().map(|p| p.ext.clone()).collect();
        self.drv_entry
            .set_placeholder_text(format_part_placeholder(&drvs).as_deref());
        self.dir_entry
            .set_placeholder_text(format_part_placeholder(&dirs).as_deref());
        self.stem_entry
            .set_placeholder_text(format_part_placeholder(&stems).as_deref());
        self.ext_entry
            .set_placeholder_text(format_part_placeholder(&exts).as_deref());
    }

    fn sync_multi_header_scrollbar_margin(&self) {
        let scroll_w = self.multi_scroll.width();
        let rows_w = self.multi_rows_box.width();
        let margin_end = if scroll_w > 0 && rows_w > 0 {
            (scroll_w - rows_w).max(4)
        } else {
            4
        };
        if self.multi_header_row.margin_end() != margin_end {
            self.multi_header_row.set_margin_end(margin_end);
        }
    }

    fn sync_multi_header(
        &self,
        items: &[MultiItemOutcome],
        common_dir: Option<&str>,
    ) {
        self.multi_common_lbl.set_text(common_dir.unwrap_or(""));
        self.multi_header_row.set_visible(true);
        let matched = items.iter().filter(|it| it.matched).count();
        let checked = items.iter().filter(|it| it.is_active()).count();
        let (glyph, on, sensitive) = if matched == 0 {
            ("", false, false)
        } else if checked == matched {
            ("✓", true, true)
        } else if checked > 0 {
            ("−", true, true)
        } else {
            ("", false, true)
        };
        self.multi_all_glyph.set_text(glyph);
        set_class(&self.multi_all_glyph, "path-multi-check-on", on);
        self.multi_all_check.set_sensitive(sensitive);
    }

    fn refresh_multi_area(
        self: &Rc<Self>,
        items: &[MultiItemOutcome],
        choice: Option<PathConflictChoice>,
        serial_mode: bool,
    ) {
        if !self.is_multi {
            self.multi_area.set_visible(false);
            return;
        }
        let preview = build_multi_preview(items, choice, serial_mode);
        let side = self.active_side.get();
        let editing_idx = self.editing_multi_row.get();
        self.sync_multi_header(items, preview.common_dir.as_deref());

        if editing_idx.is_some() {
            let widgets = self.multi_row_widgets.borrow();
            for w in widgets.iter() {
                if let Some(row) =
                    preview.rows.iter().find(|r| r.source_idx == w.source_idx)
                {
                    let skip = editing_idx == Some(w.source_idx);
                    w.sync_row(row, side, skip, &self.syncing);
                }
            }
            self.multi_area.set_visible(true);
            return;
        }

        let single_line = should_use_single_line_multi(&preview.rows);
        let display_entries = plan_multi_display_rows(
            &preview.rows,
            self.summary_issue_rep_idx.get(),
        );
        let row_est = if single_line { 32 } else { 58 };
        let row_cnt = display_entries
            .iter()
            .filter(|e| matches!(e, MultiDisplayEntry::Row(_)))
            .count() as i32;
        let ell_cnt = display_entries
            .iter()
            .filter(|e| matches!(e, MultiDisplayEntry::Ellipsis(_)))
            .count() as i32;
        let desired_h = (row_cnt * row_est + ell_cnt * 20).min(150);
        self.multi_scroll.set_min_content_height(desired_h);

        let in_place = {
            let widgets = self.multi_row_widgets.borrow();
            let prev_key = self.multi_display_key.borrow();
            self.multi_single_line.get() == single_line
                && *self.multi_common_dir.borrow() == preview.common_dir
                && *prev_key == display_entries
                && widgets.len() == row_cnt as usize
                && display_entries
                    .iter()
                    .filter_map(|e| match e {
                        MultiDisplayEntry::Row(idx) => preview.rows.get(*idx),
                        MultiDisplayEntry::Ellipsis(_) => None,
                    })
                    .zip(widgets.iter())
                    .all(|(r, w)| w.source_idx == r.source_idx)
        };
        if in_place {
            let widgets = self.multi_row_widgets.borrow();
            let rows_iter = display_entries.iter().filter_map(|e| match e {
                MultiDisplayEntry::Row(idx) => preview.rows.get(*idx),
                MultiDisplayEntry::Ellipsis(_) => None,
            });
            for (w, row) in widgets.iter().zip(rows_iter) {
                w.sync_row(row, side, false, &self.syncing);
            }
            self.multi_area.set_visible(true);
            return;
        }

        self.multi_common_dir.replace(preview.common_dir.clone());
        self.multi_single_line.set(single_line);
        self.multi_display_key.replace(display_entries.clone());

        clear(&self.multi_rows_box);
        let from_col_group =
            gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let to_col_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let mut new_widgets = Vec::with_capacity(row_cnt as usize);

        for entry in &display_entries {
            let row = match entry {
                MultiDisplayEntry::Ellipsis(msg) => {
                    let ellipsis = gtk::Label::new(Some(msg));
                    ellipsis.add_css_class("path-multi-more");
                    ellipsis.set_halign(gtk::Align::Start);
                    ellipsis.set_xalign(0.0);
                    self.multi_rows_box.append(&ellipsis);
                    continue;
                }
                MultiDisplayEntry::Row(idx) => &preview.rows[*idx],
            };
            let w = MultiRowWidget::new(
                row,
                single_line,
                &from_col_group,
                &to_col_group,
            );
            w.sync_row(row, side, false, &self.syncing);
            self.wire_multi_row_widget(&w);
            self.multi_rows_box.append(&w.root);
            new_widgets.push(w);
        }
        self.multi_row_widgets.replace(new_widgets);
        self.multi_area.set_visible(true);
        self.sync_multi_header_scrollbar_margin();
        let st_sb = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(st) = st_sb.upgrade() {
                st.sync_multi_header_scrollbar_margin();
            }
        });
    }

    fn wire_multi_row_widget(self: &Rc<Self>, w: &MultiRowWidget) {
        let src_idx = w.source_idx;
        for (entry, side) in
            [(&w.from_entry, EditSide::From), (&w.to_entry, EditSide::To)]
        {
            let st_c = Rc::downgrade(self);
            entry.connect_changed(move |e| {
                if let Some(st) = st_c.upgrade() {
                    st.on_multi_row_edited(src_idx, side, e.text());
                }
            });
            let st_a = Rc::downgrade(self);
            entry.connect_activate(move || {
                if let Some(st) = st_a.upgrade() {
                    st.try_confirm();
                }
            });
            let focus = gtk::EventControllerFocus::new();
            let st_l = Rc::downgrade(self);
            focus.connect_leave(move |_| {
                if let Some(st) = st_l.upgrade() {
                    if st.editing_multi_row.get() == Some(src_idx) {
                        st.editing_multi_row.set(None);
                        st.refresh_preflight();
                    }
                }
            });
            entry.add_controller(focus);
        }

        let st_chk = Rc::downgrade(self);
        w.check_btn.connect_clicked(move |_| {
            let Some(st) = st_chk.upgrade() else {
                return;
            };
            {
                let mut included = st.row_included.borrow_mut();
                if let Some(slot) = included.get_mut(src_idx) {
                    *slot = !*slot;
                }
            }
            if st.editing_multi_row.get() == Some(src_idx) {
                st.editing_multi_row.set(None);
            }
            st.refresh_preflight();
        });
    }

    fn recompute_single_serial(&self) {
        let mut base_parts = self.to_parts.borrow().clone();
        if let Some(orig) = self.saved_to_stem.borrow().as_ref() {
            base_parts.stem = orig.clone();
        }
        let base_raw = join_path(&base_parts, self.dir_only);
        let next = next_serial_path(
            &base_raw,
            self.env.as_ref(),
            1,
            self.serial_sep.get(),
        );
        let mounts = self.env.drv_candidates();
        let next_parts = split_path_with_mounts(&next, self.dir_only, &mounts);
        self.to_parts.replace(next_parts);
        self.to_raw.replace(next);
    }

    fn set_serial_mode(self: &Rc<Self>, on: bool) {
        if self.serial_mode.get() == on {
            return;
        }
        if on {
            let cur_stem = self.to_parts.borrow().stem.clone();
            if !can_enable_serial_for(&self.to_parts.borrow(), self.is_multi) {
                self.syncing.set(true);
                self.serial_btn.set_active(false);
                self.syncing.set(false);
                return;
            }
            self.saved_to_stem.replace(Some(cur_stem));
            self.serial_mode.set(true);
            if !self.is_multi {
                self.recompute_single_serial();
                if self.active_side.get() == EditSide::To {
                    self.syncing.set(true);
                    self.full_entry.set_text(&self.to_raw.borrow());
                    self.syncing.set(false);
                }
            }
            self.refresh_all();
        } else {
            self.serial_mode.set(false);
            if let Some(orig_stem) = self.saved_to_stem.borrow_mut().take() {
                let mut parts = self.to_parts.borrow().clone();
                parts.stem = orig_stem;
                let raw = join_path(&parts, self.dir_only);
                self.to_parts.replace(parts);
                self.to_raw.replace(raw);
            }
            if self.active_side.get() == EditSide::To {
                self.load_active_into_entries();
            }
            self.refresh_all();
        }
    }

    fn sync_serial_widgets(
        &self,
        state: &PreflightState,
        conflict_resolved: bool,
    ) {
        let on_to = self.active_side.get() == EditSide::To;
        let serial_on = self.serial_mode.get();
        let cur_sep = self.serial_sep.get();
        let can_enable = serial_on
            || can_enable_serial_for(&self.to_parts.borrow(), self.is_multi);
        let warn =
            !serial_on && state.conflict_key.is_some() && !conflict_resolved;

        self.serial_btn.set_label(cur_sep.label());
        set_class(&self.serial_group, "path-serial-hidden", !on_to);
        self.serial_btn.set_can_target(on_to);
        self.serial_btn.set_focusable(on_to);
        self.serial_menu_btn.set_can_target(on_to);
        self.serial_menu_btn.set_focusable(on_to);
        self.serial_btn.set_sensitive(can_enable);
        self.serial_menu_btn.set_sensitive(can_enable);
        set_class(&self.serial_btn, "path-serial-warn", warn);
        set_class(&self.serial_menu_btn, "path-serial-warn", warn);
        set_class(&self.serial_menu_btn, "path-serial-checked", serial_on);
        self.syncing.set(true);
        self.serial_btn.set_active(serial_on);
        self.syncing.set(false);

        let lock_stem = on_to && serial_on;
        self.stem_entry.set_editable(!lock_stem);
        set_class(
            &self.stem_entry,
            "path-entry-readonly",
            lock_stem && self.is_multi,
        );
        if lock_stem {
            self.syncing.set(true);
            if !self.is_multi {
                self.stem_entry.set_text(&self.to_parts.borrow().stem);
                self.full_entry.set_text(&self.to_raw.borrow());
            } else {
                let base_stem = self.to_parts.borrow().stem.clone();
                if base_stem.trim().is_empty() {
                    self.stem_entry.set_text("");
                } else {
                    let active_count = state
                        .multi_items
                        .iter()
                        .filter(|it| it.is_active())
                        .count();
                    let display = format_multi_serial_stem(
                        &base_stem,
                        active_count,
                        cur_sep,
                    );
                    self.stem_entry.set_text(&display);
                    self.stem_entry.set_position(0);
                }
            }
            self.syncing.set(false);
        }
    }

    fn refresh_replaced_index(self: &Rc<Self>) {
        let target_strs: Vec<String> = {
            let pre = self.preflight.borrow();
            if pre.is_multi {
                pre.multi_items
                    .iter()
                    .filter(|it| it.is_active())
                    .map(|it| it.from.clone())
                    .collect()
            } else {
                vec![self.from_raw.borrow().clone()]
            }
        };
        let target_paths: Vec<PathBuf> =
            target_strs.iter().map(PathBuf::from).collect();
        if let Some(cb) = &self.on_refresh {
            if cb(&target_paths).is_err() {
                return;
            }
        } else {
            self.refreshed_paths.borrow_mut().extend(target_paths);
        }
        self.env.mark_refreshed(&target_strs);
        self.consent.borrow_mut().replaced_consented = false;
        self.refresh_preflight();
    }

    fn refresh_preflight(self: &Rc<Self>) {
        let from_raw = self.from_raw.borrow().clone();
        let to_raw = self.to_raw.borrow().clone();
        let from_parts = self.from_parts.borrow().clone();
        let to_parts = self.to_parts.borrow().clone();
        let serial_mode = self.serial_mode.get();
        let serial_sep = self.serial_sep.get();
        let sources = self.source_paths.borrow();
        let overrides = self.to_overrides.borrow();
        let included = self.row_included.borrow();
        let input = PreflightInput {
            op: self.op.get(),
            from_raw: &from_raw,
            to_raw: &to_raw,
            to_parts: &to_parts,
            from_parts: &from_parts,
            active_side: self.active_side.get(),
            dir_only: self.dir_only,
            source_is_dir: self.source_is_dir,
            source_is_itemfile: self.source_is_itemfile,
            source_is_abstract_item: self.source_is_abstract_item,
            source_paths: if self.is_multi { &sources } else { &[] },
            source_abstract_flags: &self.source_abstract_flags,
            source_display_names: &self.source_display_names,
            source_default_filenames: &self.source_default_filenames,
            to_overrides: &overrides,
            row_included: &included,
            serial_mode,
            serial_sep,
            env: self.env.as_ref(),
        };
        let state = evaluate_preflight(&input);
        drop(included);
        drop(sources);
        drop(overrides);

        if !serial_mode && !self.serial_sep_manual.get() {
            let stems: Vec<String> = if state.is_multi {
                state
                    .multi_items
                    .iter()
                    .filter(|it| it.is_active())
                    .filter_map(|it| it.to.as_deref())
                    .map(|p| split_filename(&display_basename(p)).0)
                    .collect()
            } else {
                vec![to_parts.stem.clone()]
            };
            self.serial_sep.set(default_serial_sep(&stems));
        }

        let mut consent = self.consent.borrow_mut();
        consent.sync_with(&state);
        let conflict_choice = consent.conflict_choice;
        let mkdir_on = consent.mkdir_consented;
        let outside_on = consent.outside_index_consented;
        let replaced_on = consent.replaced_consented;
        let can_exec = consent.can_execute(&state);
        let consent_snap = consent.clone();
        drop(consent);

        self.refresh_mini_cards(&state.multi_items, conflict_choice);
        self.apply_field_styles(&state, &consent_snap, &to_parts);
        self.sync_part_placeholders(&state);
        self.refresh_multi_area(
            &state.multi_items,
            conflict_choice,
            serial_mode,
        );

        let has_from_jump = state.is_multi && !state.from_ok;
        let has_extra_jump =
            state.is_multi && state.extra_error_message.is_some();
        let has_conflict_jump = state.is_multi && state.conflict_kind.is_some();
        let has_dir_jump = state.is_multi && state.missing_dir_key.is_some();
        let has_outside_jump =
            state.is_multi && state.outside_index_key.is_some();
        let has_replaced_jump = state.is_multi && state.replaced_key.is_some();

        self.from_row.set_state(state.from_ok, &state.from_label);
        self.from_row.set_jumpable(has_from_jump);
        if let Some(msg) = &state.extra_error_message {
            self.extra_err_row.set_state(false, msg);
            self.extra_err_row.set_jumpable(has_extra_jump);
            self.extra_err_row.root.set_visible(true);
        } else {
            self.extra_err_row.root.set_visible(false);
        }

        match state.conflict_kind {
            None => self.conflict_slot.sync_ok(&state.conflict_label),
            Some(kind) if !state.is_multi && kind.can_overwrite() => {
                self.conflict_slot.sync_single_toggle(
                    &single_conflict_overwrite_label(&state.conflict_prefix),
                    PathConflictChoice::Overwrite,
                    conflict_choice == Some(PathConflictChoice::Overwrite),
                    false,
                );
            }
            Some(kind) if !state.is_multi => {
                self.conflict_slot.sync_error(&single_conflict_error_label(
                    kind,
                    &state.conflict_prefix,
                    self.op.get(),
                ));
            }
            Some(TargetConflict::Duplicate) => {
                self.conflict_slot.sync_single_toggle(
                    &multi_skip_only_label(
                        TargetConflict::Duplicate,
                        state.conflict_count,
                    ),
                    PathConflictChoice::Skip,
                    conflict_choice == Some(PathConflictChoice::Skip),
                    has_conflict_jump,
                );
            }
            Some(kind) if !kind.can_overwrite() => {
                self.conflict_slot.sync_multi_choice(
                    &state.conflict_prefix,
                    &[PathConflictChoice::Rename, PathConflictChoice::Skip],
                    conflict_choice,
                );
            }
            Some(_) => {
                self.conflict_slot.sync_multi_choice(
                    &state.conflict_prefix,
                    &[
                        PathConflictChoice::Rename,
                        PathConflictChoice::Overwrite,
                        PathConflictChoice::Skip,
                    ],
                    conflict_choice,
                );
            }
        }
        self.conflict_slot
            .choice_row
            .jump_btn
            .set_visible(has_conflict_jump);
        self.sync_serial_widgets(&state, conflict_choice.is_some());
        self.sync_from_readonly_widgets();

        self.dir_slot.root.set_visible(state.show_dir_row);
        if state.show_dir_row {
            self.dir_slot.sync(
                state.missing_dir_key.is_some(),
                &state.dir_label,
                mkdir_on,
            );
            self.dir_slot.jump_btn.set_visible(has_dir_jump);
        }

        if state.outside_index_key.is_some() {
            self.outside_index_row.set_label(
                "dirがindexに含まれていません。dirをindexに追加します。",
            );
            self.outside_index_row.set_active(outside_on);
            self.outside_index_jump_btn.set_visible(has_outside_jump);
            self.outside_index_box.set_visible(true);
        } else {
            self.outside_index_box.set_visible(false);
        }

        if state.replaced_key.is_some() {
            self.replaced_row.sync(
                "From が更新されました。",
                &[PathReplacedChoice::Refresh, PathReplacedChoice::Ignore],
                replaced_on.then_some(PathReplacedChoice::Ignore),
            );
            self.replaced_row.jump_btn.set_visible(has_replaced_jump);
            self.replaced_row.root.set_visible(true);
        } else {
            self.replaced_row.root.set_visible(false);
        }

        self.inherit_slot.sync(
            self.op.get() == OpKind::Copy,
            "タグを引き継ぎます",
            self.inherit_tags.get(),
        );

        let order = checklist_row_order(&state);
        let mut prev: Option<&gtk::Widget> = None;
        for kind in order {
            let widget: &gtk::Widget = match kind {
                ChecklistRowKind::ExtraErr => {
                    self.extra_err_row.root.upcast_ref()
                }
                ChecklistRowKind::From => self.from_row.root.upcast_ref(),
                ChecklistRowKind::Conflict => {
                    self.conflict_slot.root.upcast_ref()
                }
                ChecklistRowKind::Dir => self.dir_slot.root.upcast_ref(),
                ChecklistRowKind::OutsideIndex => {
                    self.outside_index_box.upcast_ref()
                }
                ChecklistRowKind::Replaced => {
                    self.replaced_row.root.upcast_ref()
                }
                ChecklistRowKind::Inherit => {
                    self.inherit_slot.root.upcast_ref()
                }
            };
            self.checklist_box.reorder_child_after(widget, prev);
            prev = Some(widget);
        }
        if let Some(note) = &self.skipped_note {
            self.checklist_box.reorder_child_after(note, prev);
        }

        let (from_lbl, to_lbl, op_label) = if self.all_abstract_items {
            ("From (アイテム)", "To (作成先)", "ファイル化")
        } else {
            match self.op.get() {
                OpKind::Move => ("From (移動元)", "To (移動先)", "移動"),
                OpKind::Copy => ("From (コピー元)", "To (コピー先)", "コピー"),
            }
        };
        self.from_toggle.set_label(from_lbl);
        self.to_toggle.set_label(to_lbl);
        self.full_arrow
            .set_text(if state.no_change { "=" } else { "→" });
        set_class(&self.full_arrow, "path-full-arrow-same", state.no_change);
        self.confirm_btn.set_label(op_label);
        self.confirm_btn.set_sensitive(can_exec);
        self.modal.set_primary_sensitive(can_exec);
        self.preflight.replace(state);
    }

    fn sync_full_pair(&self) {
        self.from_line.set_visible(!self.is_multi);
        self.to_line.set_visible(!self.is_multi);
        self.multi_area.set_visible(self.is_multi);
        if self.is_multi {
            return;
        }
        let from_raw = self.from_raw.borrow().clone();
        let to_raw = self.to_raw.borrow().clone();
        self.from_preview_lbl.set_text(&from_raw);
        self.to_preview_lbl.set_text(&to_raw);
        let side = self.active_side.get();
        let (target_slot, show_from_prev, show_to_prev) = match side {
            EditSide::From => (&self.from_full_slot, false, true),
            EditSide::To => (&self.to_full_slot, true, false),
        };
        self.from_preview_lbl.set_visible(show_from_prev);
        self.to_preview_lbl.set_visible(show_to_prev);
        let current_parent =
            self.full_entry.view.parent().and_downcast::<gtk::Box>();
        let already_there =
            current_parent.as_ref().is_some_and(|p| p == target_slot);
        if !already_there {
            if let Some(parent) = current_parent {
                parent.remove(&self.full_entry.view);
            }
            target_slot.append(&self.full_entry.view);
        }
    }

    fn refresh_all(self: &Rc<Self>) {
        self.sync_full_pair();
        self.refresh_preflight();
    }

    fn is_from_readonly(&self) -> bool {
        self.active_side.get() == EditSide::From
            && (self.source_is_abstract_item
                || (self.is_multi && self.all_abstract_items))
    }

    fn sync_from_readonly_widgets(&self) {
        let ro = self.is_from_readonly();
        for entry in [&self.drv_entry, &self.dir_entry, &self.ext_entry] {
            entry.set_editable(!ro);
            set_class(entry, "path-entry-readonly", ro);
        }
        self.full_entry.set_editable(!ro);
        set_class(&self.full_entry.view, "path-entry-readonly", ro);
        self.drv_cand_btn.set_sensitive(!ro);
        if ro {
            self.stem_entry.set_editable(false);
            set_class(&self.stem_entry, "path-entry-readonly", true);
        }
    }

    fn commit_part_formatting(self: &Rc<Self>) {
        if self.syncing.get() || self.is_from_readonly() {
            return;
        }
        let drv_in = self.drv_entry.text().to_string();
        let dir_in = self.dir_entry.text().to_string();
        let on_to_serial =
            self.active_side.get() == EditSide::To && self.serial_mode.get();
        let stem_in = if on_to_serial {
            self.saved_to_stem
                .borrow()
                .clone()
                .unwrap_or_else(|| self.to_parts.borrow().stem.clone())
        } else {
            self.stem_entry.text().to_string()
        };
        let ext_in = self.ext_entry.text().to_string();
        let windows_sep = has_windows_drive_prefix(drv_in.trim());
        let drv = format_drv_on_commit(&drv_in, windows_sep);
        let dir = format_dir_on_commit(&dir_in, windows_sep);
        let ext = if self.dir_only {
            ext_in.clone()
        } else {
            format_ext_on_commit(&ext_in)
        };
        if drv == drv_in && dir == dir_in && ext == ext_in {
            return;
        }
        let parts = PathParts {
            drv: drv.clone(),
            dir: dir.clone(),
            stem: stem_in,
            ext: ext.clone(),
            windows_sep,
        };
        if self.is_multi && self.active_side.get() == EditSide::To {
            for ov in self.to_overrides.borrow_mut().iter_mut() {
                *ov = None;
            }
        }
        let raw = join_path(&parts, self.dir_only);
        self.set_active_parts_and_raw(parts, raw.clone());
        let display_raw = if on_to_serial && !self.is_multi {
            self.recompute_single_serial();
            self.to_raw.borrow().clone()
        } else {
            raw
        };
        self.syncing.set(true);
        if drv != drv_in {
            self.drv_entry.set_text(&drv);
        }
        if dir != dir_in {
            self.dir_entry.set_text(&dir);
        }
        if ext != ext_in {
            self.ext_entry.set_text(&ext);
        }
        self.full_entry.set_text(&display_raw);
        self.syncing.set(false);
        self.refresh_all();
    }

    fn on_part_edited(self: &Rc<Self>) {
        if self.syncing.get() || self.is_from_readonly() {
            return;
        }
        let drv = self.drv_entry.text().to_string();
        let dir = self.dir_entry.text().to_string();
        let on_to_serial =
            self.active_side.get() == EditSide::To && self.serial_mode.get();
        let stem = if on_to_serial {
            self.saved_to_stem
                .borrow()
                .clone()
                .unwrap_or_else(|| self.to_parts.borrow().stem.clone())
        } else {
            self.stem_entry.text().to_string()
        };
        let ext = self.ext_entry.text().to_string();
        let windows_sep = has_windows_drive_prefix(drv.trim());
        let parts = PathParts {
            drv,
            dir,
            stem,
            ext,
            windows_sep,
        };
        if self.is_multi && self.active_side.get() == EditSide::To {
            for ov in self.to_overrides.borrow_mut().iter_mut() {
                *ov = None;
            }
        }
        let raw = join_path(&parts, self.dir_only);
        self.set_active_parts_and_raw(parts, raw.clone());
        let display_raw = if on_to_serial && !self.is_multi {
            self.recompute_single_serial();
            self.to_raw.borrow().clone()
        } else {
            raw
        };
        self.syncing.set(true);
        self.full_entry.set_text(&display_raw);
        self.syncing.set(false);
        self.refresh_all();
    }

    fn on_full_edited(self: &Rc<Self>) {
        if self.syncing.get() || self.is_from_readonly() {
            return;
        }
        if self.active_side.get() == EditSide::To && self.serial_mode.get() {
            self.serial_mode.set(false);
            self.saved_to_stem.replace(None);
        }
        let raw = self.full_entry.text();
        let mounts = self.env.drv_candidates();
        let parts = split_path_with_mounts(&raw, self.dir_only, &mounts);
        self.set_active_parts_and_raw(parts.clone(), raw);
        self.syncing.set(true);
        self.drv_entry.set_text(&parts.drv);
        self.dir_entry.set_text(&parts.dir);
        self.stem_entry.set_text(&parts.stem);
        self.ext_entry.set_text(&parts.ext);
        self.syncing.set(false);
        self.refresh_all();
    }

    fn refresh_dir_completion(self: &Rc<Self>, force_open: bool) {
        self.floating_menu.close();
        let drv = self.drv_entry.text().to_string();
        let query = self.dir_entry.text().to_string();
        let st_pick = Rc::downgrade(self);
        self.dir_completion.refresh(
            &self.dir_entry,
            &self.card_wrap,
            self.env.as_ref(),
            &drv,
            &query,
            force_open,
            move |picked| {
                if let Some(st) = st_pick.upgrade() {
                    st.apply_dir_candidate(picked);
                }
            },
        );
    }

    fn apply_dir_candidate(self: &Rc<Self>, path: String) {
        self.syncing.set(true);
        self.dir_entry.set_text(&path);
        self.dir_entry.set_position(-1);
        self.syncing.set(false);
        self.dir_completion.close();
        self.on_part_edited();
        self.dir_entry.grab_focus();
        self.dir_entry.set_position(-1);
    }

    fn jump_to_checklist_category(self: &Rc<Self>, cat: JumpCategory) {
        let (targets, items, choice, serial_mode) = {
            let pre = self.preflight.borrow();
            let targets =
                jump_target_source_indices(cat, &pre, self.env.as_ref());
            let choice = self.consent.borrow().conflict_choice;
            (
                targets,
                pre.multi_items.clone(),
                choice,
                self.serial_mode.get(),
            )
        };
        let Some(next_pos) =
            next_jump_index(self.jump_state.get(), cat, targets.len())
        else {
            return;
        };
        self.jump_state.set(Some((cat, next_pos)));
        let target_src = targets[next_pos];
        let already_shown = self
            .multi_row_widgets
            .borrow()
            .iter()
            .any(|w| w.source_idx == target_src);
        let mut rebuilt = false;
        if !already_shown {
            let preview = build_multi_preview(&items, choice, serial_mode);
            let issue_pos = preview
                .rows
                .iter()
                .filter(|r| r.err || r.warn || r.has_conflict)
                .position(|r| r.source_idx == target_src);
            if let Some(pos) = issue_pos {
                self.summary_issue_rep_idx.set(pos);
                self.editing_multi_row.set(None);
                self.refresh_multi_area(&items, choice, serial_mode);
                rebuilt = true;
            }
        }
        let st_weak = Rc::downgrade(self);
        let highlight = move || {
            let Some(st) = st_weak.upgrade() else {
                return;
            };
            let side = st.active_side.get();
            let widgets = st.multi_row_widgets.borrow();
            let mut found = None;
            for w in widgets.iter() {
                set_class(
                    &w.root,
                    "path-multi-row-jump",
                    w.source_idx == target_src,
                );
                if w.source_idx == target_src {
                    found = Some((
                        w.root.clone(),
                        if side == EditSide::From {
                            w.from_entry.clone()
                        } else {
                            w.to_entry.clone()
                        },
                    ));
                }
            }
            drop(widgets);
            let Some((row_widget, entry)) = found else {
                return;
            };
            let pt = gtk::graphene::Point::new(0.0, 0.0);
            if let Some(mapped) =
                row_widget.compute_point(&st.multi_rows_box, &pt)
            {
                let vadj = st.multi_scroll.vadjustment();
                let page = vadj.page_size();
                let upper = vadj.upper();
                let center = f64::from(mapped.y())
                    + f64::from(row_widget.height()) * 0.5;
                let max_val = (upper - page).max(0.0);
                vadj.set_value((center - page * 0.5).clamp(0.0, max_val));
            }
            if entry.view.is_sensitive() {
                entry.grab_focus();
            }
            let row_w = row_widget.downgrade();
            glib::timeout_add_local_once(
                std::time::Duration::from_millis(900),
                move || {
                    if let Some(rw) = row_w.upgrade() {
                        rw.remove_css_class("path-multi-row-jump");
                    }
                },
            );
        };
        if rebuilt {
            glib::idle_add_local_once(highlight);
        } else {
            highlight();
        }
    }

    fn switch_side(self: &Rc<Self>, side: EditSide) {
        if self.active_side.get() == side {
            return;
        }
        self.floating_menu.close();
        self.dir_completion.close();
        self.commit_part_formatting();
        self.editing_multi_row.set(None);
        self.active_side.set(side);
        self.load_active_into_entries();
        self.refresh_all();
    }

    fn try_confirm(self: &Rc<Self>) {
        self.commit_part_formatting();
        let can_exec = {
            let pre = self.preflight.borrow();
            self.consent.borrow().can_execute(&pre)
        };
        if can_exec {
            self.modal.submit(0);
        }
    }

    #[cfg(test)]
    pub(super) fn from_row_text(&self) -> String {
        self.from_row.text.text().to_string()
    }

    #[cfg(test)]
    pub(super) fn first_conflict_option_label(&self) -> Option<String> {
        self.conflict_slot
            .choice_row
            .buttons
            .first()
            .and_then(|(_, btn, _)| btn.label().map(|s| s.to_string()))
    }

    #[cfg(test)]
    pub(super) fn set_serial_for_test(self: &Rc<Self>, on: bool) {
        self.set_serial_mode(on);
    }

    #[cfg(test)]
    pub(super) fn stem_entry_texts(&self) -> (String, Option<String>) {
        (
            self.stem_entry.text().to_string(),
            self.stem_entry.placeholder_text().map(|s| s.to_string()),
        )
    }

    #[cfg(test)]
    pub(super) fn from_card_texts(&self) -> (String, String) {
        (
            self.from_card.title.text().to_string(),
            self.from_card.sub.text().to_string(),
        )
    }

    #[cfg(test)]
    pub(super) fn from_preview_text(&self) -> String {
        self.from_preview_lbl.text().to_string()
    }

    #[cfg(test)]
    pub(super) fn to_raw_text(&self) -> String {
        self.to_raw.borrow().clone()
    }

    #[cfg(test)]
    pub(super) fn confirm_label(&self) -> String {
        self.confirm_btn
            .label()
            .map(|s| s.to_string())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn switch_side_for_test(self: &Rc<Self>, side: EditSide) {
        self.switch_side(side);
    }

    #[cfg(test)]
    pub(super) fn from_entries_editable(&self) -> bool {
        self.drv_entry.is_editable()
            || self.dir_entry.is_editable()
            || self.stem_entry.is_editable()
            || self.ext_entry.is_editable()
            || self.full_entry.view.is_editable()
    }

    #[cfg(test)]
    pub(super) fn multi_from_entries_state(
        &self,
    ) -> Vec<(String, String, bool)> {
        self.multi_row_widgets
            .borrow()
            .iter()
            .map(|w| {
                (
                    w.from_lbl.text().to_string(),
                    w.to_lbl.text().to_string(),
                    w.from_entry.view.is_visible(),
                )
            })
            .collect()
    }
}

fn attach_commit_on_blur(entry: &gtk::Entry, state: &Weak<CardState>) {
    let focus = gtk::EventControllerFocus::new();
    let st_weak = state.clone();
    focus.connect_leave(move |_| {
        if let Some(st) = st_weak.upgrade() {
            st.commit_part_formatting();
        }
    });
    entry.add_controller(focus);
}

fn attach_click_jump(
    state: &Weak<CardState>,
    widget: &impl IsA<gtk::Widget>,
    cat: JumpCategory,
) {
    let click = gtk::GestureClick::new();
    click.set_button(1);
    let st_j = state.clone();
    click.connect_released(move |_, _, _, _| {
        if let Some(st) = st_j.upgrade() {
            st.jump_to_checklist_category(cat);
        }
    });
    widget.add_controller(click);
}

fn wire_card_events(
    state: &Rc<CardState>,
    move_btn: &gtk::ToggleButton,
    copy_btn: &gtk::ToggleButton,
    cancel_btn: &gtk::Button,
    drv_cand_btn: &gtk::Button,
) {
    let st_w = Rc::downgrade(state);

    let st_from = st_w.clone();
    state.from_toggle.connect_toggled(move |b| {
        if b.is_active() {
            if let Some(st) = st_from.upgrade() {
                st.switch_side(EditSide::From);
            }
        }
    });
    let st_to = st_w.clone();
    state.to_toggle.connect_toggled(move |b| {
        if b.is_active() {
            if let Some(st) = st_to.upgrade() {
                st.switch_side(EditSide::To);
            }
        }
    });

    let from_click = gtk::GestureClick::new();
    from_click.set_button(1);
    let st_fc = st_w.clone();
    from_click.connect_released(move |_, _, _, _| {
        if let Some(st) = st_fc.upgrade() {
            st.from_toggle.set_active(true);
        }
    });
    state.from_card.frame.add_controller(from_click);

    let to_click = gtk::GestureClick::new();
    to_click.set_button(1);
    let st_tc = st_w.clone();
    to_click.connect_released(move |_, _, _, _| {
        if let Some(st) = st_tc.upgrade() {
            st.to_toggle.set_active(true);
        }
    });
    state.to_card.frame.add_controller(to_click);

    for entry in [
        &state.drv_entry,
        &state.dir_entry,
        &state.stem_entry,
        &state.ext_entry,
    ] {
        let st_p = st_w.clone();
        entry.connect_changed(move |_| {
            if let Some(st) = st_p.upgrade() {
                st.on_part_edited();
            }
        });
        let st_a = st_w.clone();
        entry.connect_activate(move |_| {
            if let Some(st) = st_a.upgrade() {
                st.try_confirm();
            }
        });
    }
    attach_commit_on_blur(&state.drv_entry, &st_w);
    attach_commit_on_blur(&state.dir_entry, &st_w);
    attach_commit_on_blur(&state.ext_entry, &st_w);

    let st_dir_c = st_w.clone();
    state.dir_entry.connect_changed(move |_| {
        if let Some(st) = st_dir_c.upgrade() {
            if !st.syncing.get() {
                st.refresh_dir_completion(false);
            }
        }
    });
    let dir_key = gtk::EventControllerKey::new();
    dir_key.set_propagation_phase(gtk::PropagationPhase::Capture);
    let st_dk = st_w.clone();
    dir_key.connect_key_pressed(move |_, keyval, _, _| {
        let Some(st) = st_dk.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let open = st.dir_completion.panel.is_visible();
        match keyval {
            gdk::Key::Down => {
                if open && !st.dir_completion.items.borrow().is_empty() {
                    st.dir_completion.move_selection(1);
                } else {
                    st.refresh_dir_completion(true);
                }
                glib::Propagation::Stop
            }
            gdk::Key::Up if open => {
                st.dir_completion.move_selection(-1);
                glib::Propagation::Stop
            }
            gdk::Key::Escape if open => {
                st.dir_completion.close();
                glib::Propagation::Stop
            }
            gdk::Key::Return | gdk::Key::KP_Enter if open => {
                if let Some(picked) = st.dir_completion.pick_selected() {
                    st.apply_dir_candidate(picked);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
            _ => glib::Propagation::Proceed,
        }
    });
    state.dir_entry.add_controller(dir_key);
    let dir_focus = gtk::EventControllerFocus::new();
    let st_df = st_w.clone();
    dir_focus.connect_leave(move |_| {
        let st_idle = st_df.clone();
        glib::idle_add_local_once(move || {
            let Some(st) = st_idle.upgrade() else {
                return;
            };
            if !st.dir_entry.has_focus() && !st.dir_completion.panel.has_focus()
            {
                st.dir_completion.close();
            }
        });
    });
    state.dir_entry.add_controller(dir_focus);

    let st_all = st_w.clone();
    state.multi_all_check.connect_clicked(move |_| {
        let Some(st) = st_all.upgrade() else {
            return;
        };
        let matched_indices: Vec<usize> = st
            .preflight
            .borrow()
            .multi_items
            .iter()
            .filter(|it| it.matched)
            .map(|it| it.source_idx)
            .collect();
        if matched_indices.is_empty() {
            return;
        }
        let mut included = st.row_included.borrow_mut();
        let all_on = matched_indices
            .iter()
            .all(|&idx| included.get(idx).copied().unwrap_or(true));
        let next = !all_on;
        for idx in matched_indices {
            if let Some(slot) = included.get_mut(idx) {
                *slot = next;
            }
        }
        drop(included);
        st.editing_multi_row.set(None);
        st.refresh_preflight();
    });

    let st_f = st_w.clone();
    state.full_entry.connect_changed(move |_| {
        if let Some(st) = st_f.upgrade() {
            st.on_full_edited();
        }
    });
    let st_fa = st_w.clone();
    state.full_entry.connect_activate(move || {
        if let Some(st) = st_fa.upgrade() {
            st.try_confirm();
        }
    });

    let vadj = state.multi_scroll.vadjustment();
    let st_vadj = st_w.clone();
    vadj.connect_changed(move |_| {
        let st_idle = st_vadj.clone();
        glib::idle_add_local_once(move || {
            if let Some(st) = st_idle.upgrade() {
                st.sync_multi_header_scrollbar_margin();
            }
        });
    });
    let vbar = state.multi_scroll.vscrollbar();
    let st_vbar = st_w.clone();
    vbar.connect_visible_notify(move |_| {
        let st_idle = st_vbar.clone();
        glib::idle_add_local_once(move || {
            if let Some(st) = st_idle.upgrade() {
                st.sync_multi_header_scrollbar_margin();
            }
        });
    });

    let st_mv = st_w.clone();
    move_btn.connect_toggled(move |b| {
        if b.is_active() {
            if let Some(st) = st_mv.upgrade() {
                st.op.set(OpKind::Move);
                st.refresh_preflight();
            }
        }
    });
    let st_cp = st_w.clone();
    copy_btn.connect_toggled(move |b| {
        if b.is_active() {
            if let Some(st) = st_cp.upgrade() {
                st.op.set(OpKind::Copy);
                st.refresh_preflight();
            }
        }
    });

    let st_sr = st_w.clone();
    state.serial_btn.connect_toggled(move |b| {
        if let Some(st) = st_sr.upgrade() {
            if !st.syncing.get() {
                st.set_serial_mode(b.is_active());
            }
        }
    });
    let st_ov = st_w.clone();
    state
        .conflict_slot
        .overwrite_row
        .connect_toggled(move |on| {
            let Some(st) = st_ov.upgrade() else {
                return;
            };
            let choice = st.conflict_slot.single_toggle_choice.get();
            st.consent.borrow_mut().conflict_choice = on.then_some(choice);
            st.refresh_preflight();
        });
    let st_cf = st_w.clone();
    state
        .conflict_slot
        .choice_row
        .connect_selected(move |choice| {
            let Some(st) = st_cf.upgrade() else {
                return;
            };
            let mut consent = st.consent.borrow_mut();
            consent.conflict_choice = if consent.conflict_choice == Some(choice)
            {
                None
            } else {
                Some(choice)
            };
            drop(consent);
            st.refresh_preflight();
        });
    let st_mk = st_w.clone();
    state.dir_slot.toggle_row.connect_toggled(move |on| {
        if let Some(st) = st_mk.upgrade() {
            st.consent.borrow_mut().mkdir_consented = on;
            st.refresh_preflight();
        }
    });
    let st_oi = st_w.clone();
    state.outside_index_row.connect_toggled(move |on| {
        if let Some(st) = st_oi.upgrade() {
            st.consent.borrow_mut().outside_index_consented = on;
            st.refresh_preflight();
        }
    });
    let st_rp = st_w.clone();
    state
        .replaced_row
        .connect_selected(move |choice| match choice {
            PathReplacedChoice::Refresh => {
                if let Some(st) = st_rp.upgrade() {
                    st.refresh_replaced_index();
                }
            }
            PathReplacedChoice::Ignore => {
                if let Some(st) = st_rp.upgrade() {
                    let mut consent = st.consent.borrow_mut();
                    consent.replaced_consented = !consent.replaced_consented;
                    drop(consent);
                    st.refresh_preflight();
                }
            }
        });
    let st_inh = st_w.clone();
    state.inherit_slot.toggle_row.connect_toggled(move |on| {
        if let Some(st) = st_inh.upgrade() {
            st.inherit_tags.set(on);
        }
    });

    attach_click_jump(&st_w, &state.from_row.root, JumpCategory::FromError);
    attach_click_jump(
        &st_w,
        &state.extra_err_row.root,
        JumpCategory::ExtraError,
    );

    let st_cfj = st_w.clone();
    state
        .conflict_slot
        .choice_row
        .jump_btn
        .connect_clicked(move |_| {
            if let Some(st) = st_cfj.upgrade() {
                st.jump_to_checklist_category(JumpCategory::Conflict);
            }
        });
    let st_rpj = st_w.clone();
    state.replaced_row.jump_btn.connect_clicked(move |_| {
        if let Some(st) = st_rpj.upgrade() {
            st.jump_to_checklist_category(JumpCategory::Replaced);
        }
    });
    let st_cj = st_w.clone();
    state
        .conflict_slot
        .overwrite_jump_btn
        .connect_clicked(move |_| {
            if let Some(st) = st_cj.upgrade() {
                st.jump_to_checklist_category(JumpCategory::Conflict);
            }
        });
    let st_dj = st_w.clone();
    state.dir_slot.jump_btn.connect_clicked(move |_| {
        if let Some(st) = st_dj.upgrade() {
            st.jump_to_checklist_category(JumpCategory::MissingDir);
        }
    });
    let st_oj = st_w.clone();
    state.outside_index_jump_btn.connect_clicked(move |_| {
        if let Some(st) = st_oj.upgrade() {
            st.jump_to_checklist_category(JumpCategory::OutsideIndex);
        }
    });

    let st_ok = st_w.clone();
    state.confirm_btn.connect_clicked(move |_| {
        if let Some(st) = st_ok.upgrade() {
            st.try_confirm();
        }
    });
    let modal_cancel = state.modal.clone();
    cancel_btn.connect_clicked(move |_| modal_cancel.cancel());

    let st_dp = st_w.clone();
    drv_cand_btn.connect_clicked(move |btn| {
        let Some(st) = st_dp.upgrade() else {
            return;
        };
        st.dir_completion.close();
        if st.floating_menu.is_open_for("drv") {
            st.floating_menu.close();
            return;
        }
        clear(&st.floating_menu.panel);
        let cur = st.drv_entry.text().to_string();
        let items = st.env.drv_candidates();
        if items.is_empty() {
            let empty = gtk::Label::new(Some("候補なし"));
            empty.add_css_class("path-check-note");
            st.floating_menu.panel.append(&empty);
        } else {
            for item in items {
                let opt = gtk::Button::with_label(&item);
                opt.add_css_class("path-cand-opt");
                opt.set_cursor_from_name(Some("pointer"));
                if let Some(lbl) = opt.child().and_downcast::<gtk::Label>() {
                    lbl.set_xalign(0.0);
                }
                set_class(&opt, "path-serial-opt-active", item == cur);
                let st_c = Rc::downgrade(&st);
                opt.connect_clicked(move |_| {
                    if let Some(st) = st_c.upgrade() {
                        st.floating_menu.close();
                        st.syncing.set(true);
                        st.drv_entry.set_text(&item);
                        st.syncing.set(false);
                        st.on_part_edited();
                    }
                });
                st.floating_menu.panel.append(&opt);
            }
        }
        st.floating_menu
            .open_under("drv", btn, &st.card_wrap, false, 140);
    });

    let st_sm = st_w;
    state.serial_menu_btn.connect_clicked(move |btn| {
        let Some(st) = st_sm.upgrade() else {
            return;
        };
        st.dir_completion.close();
        if st.floating_menu.is_open_for("serial") {
            st.floating_menu.close();
            return;
        }
        clear(&st.floating_menu.panel);
        let cur_sep = st.serial_sep.get();
        for sep in [SerialSep::None, SerialSep::Underscore, SerialSep::Hyphen] {
            let opt = gtk::Button::with_label(sep.label());
            opt.add_css_class("path-serial-opt");
            opt.set_cursor_from_name(Some("pointer"));
            set_class(&opt, "path-serial-opt-active", sep == cur_sep);
            let st_opt = Rc::downgrade(&st);
            opt.connect_clicked(move |_| {
                let Some(st) = st_opt.upgrade() else {
                    return;
                };
                st.floating_menu.close();
                st.serial_sep.set(sep);
                st.serial_sep_manual.set(true);
                if st.serial_mode.get() {
                    if !st.is_multi {
                        st.recompute_single_serial();
                        if st.active_side.get() == EditSide::To {
                            st.syncing.set(true);
                            st.full_entry.set_text(&st.to_raw.borrow());
                            st.syncing.set(false);
                        }
                    }
                    st.refresh_all();
                } else {
                    st.set_serial_mode(true);
                }
            });
            st.floating_menu.panel.append(&opt);
        }
        st.floating_menu
            .open_under("serial", btn, &st.card_wrap, true, 72);
    });
}

fn compute_initial_max_display_chars(state: &CardState) -> usize {
    let pre = state.preflight.borrow();
    if pre.is_multi {
        let preview = build_multi_preview(&pre.multi_items, None, false);
        return preview
            .rows
            .iter()
            .map(|r| r.from.chars().count().max(r.to.chars().count()))
            .max()
            .unwrap_or(0);
    }
    state
        .from_raw
        .borrow()
        .chars()
        .count()
        .max(state.to_raw.borrow().chars().count())
}

fn attach_card_edge_resize(
    wrap: &gtk::Overlay,
    state: &Weak<CardState>,
    is_right: bool,
) -> gtk::Box {
    let handle = gtk::Box::new(gtk::Orientation::Vertical, 0);
    handle.add_css_class("path-card-resize-handle");
    handle.add_css_class(if is_right {
        "path-card-resize-right"
    } else {
        "path-card-resize-left"
    });
    handle.set_size_request(8, -1);
    handle.set_halign(if is_right {
        gtk::Align::End
    } else {
        gtk::Align::Start
    });
    handle.set_valign(gtk::Align::Fill);
    handle.set_cursor_from_name(Some("ew-resize"));

    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    let drag_state = Rc::new(Cell::new(None::<(i32, f64)>));

    let wrap_b = wrap.downgrade();
    let handle_b = handle.downgrade();
    let st_b = state.clone();
    let ds_b = drag_state.clone();
    drag.connect_drag_begin(move |_, x, y| {
        let (Some(w), Some(h), Some(st)) =
            (wrap_b.upgrade(), handle_b.upgrade(), st_b.upgrade())
        else {
            ds_b.set(None);
            return;
        };
        let pt = gtk::graphene::Point::new(x as f32, y as f32);
        let mapped = w
            .root()
            .and_then(|r| h.compute_point(&r, &pt))
            .map(|p| f64::from(p.x()))
            .unwrap_or(x);
        let start_w = w.width().max(CARD_MIN_WIDTH);
        ds_b.set(Some((start_w, mapped)));
        h.add_css_class("path-card-resizing");
        drop(st);
    });

    let wrap_u = wrap.downgrade();
    let handle_u = handle.downgrade();
    let st_u = state.clone();
    let ds_u = drag_state.clone();
    drag.connect_drag_update(move |gesture, dx, dy| {
        let Some((start_w, start_x)) = ds_u.get() else {
            return;
        };
        let (Some(w), Some(h), Some(st)) =
            (wrap_u.upgrade(), handle_u.upgrade(), st_u.upgrade())
        else {
            return;
        };
        let Some((bx, by)) = gesture.start_point() else {
            return;
        };
        let pt = gtk::graphene::Point::new((bx + dx) as f32, (by + dy) as f32);
        let cur_x = w
            .root()
            .and_then(|r| h.compute_point(&r, &pt))
            .map(|p| f64::from(p.x()))
            .unwrap_or(start_x + dx);
        let delta_x = cur_x - start_x;
        let container_w = st.modal.backdrop_width();
        let new_w =
            compute_resized_card_width(start_w, delta_x, is_right, container_w);
        st.modal.set_card_width(new_w);
        let st_idle = st_u.clone();
        glib::idle_add_local_once(move || {
            if let Some(st) = st_idle.upgrade() {
                st.sync_multi_header_scrollbar_margin();
            }
        });
    });

    let handle_e = handle.downgrade();
    let ds_e = drag_state;
    drag.connect_drag_end(move |_, _, _| {
        ds_e.set(None);
        if let Some(h) = handle_e.upgrade() {
            h.remove_css_class("path-card-resizing");
        }
    });
    handle.add_controller(drag);
    handle
}

struct InitialCardPaths {
    from_raw: String,
    from_parts: PathParts,
    to_raw: String,
    to_parts: PathParts,
    source_is_dir: bool,
    source_is_itemfile: bool,
    source_is_abstract_item: bool,
}

fn empty_parts() -> PathParts {
    PathParts {
        drv: String::new(),
        dir: String::new(),
        stem: String::new(),
        ext: String::new(),
        windows_sep: false,
    }
}

fn initial_state(req: &PathCardRequest, mounts: &[String]) -> InitialCardPaths {
    let is_multi = req.sources.len() > 1;
    if is_multi {
        let real_froms: Vec<String> = req
            .sources
            .iter()
            .filter(|s| !s.is_abstract_item && !s.from_path.is_empty())
            .map(|s| s.from_path.clone())
            .collect();
        let from_parts = if real_froms.is_empty() {
            empty_parts()
        } else {
            common_parts_of(&real_froms, mounts)
        };
        let base_to = req
            .dest_dir
            .as_ref()
            .map(|d| format_dir_on_commit(&d.to_string_lossy(), false))
            .map(|d| split_path_with_mounts(&format!("/{d}"), true, mounts))
            .unwrap_or_else(empty_parts);
        let to_parts = if req.relocate_tags.is_empty() {
            base_to
        } else {
            apply_relocate_tags_to_parts(&base_to, &req.relocate_tags, mounts)
        };
        let to_raw = join_path(
            &to_parts,
            to_parts.stem.is_empty() && to_parts.ext.is_empty(),
        );
        return InitialCardPaths {
            from_raw: String::new(),
            from_parts,
            to_raw,
            to_parts,
            source_is_dir: false,
            source_is_itemfile: false,
            source_is_abstract_item: false,
        };
    }
    let Some(only) = req.sources.first() else {
        return InitialCardPaths {
            from_raw: String::new(),
            from_parts: empty_parts(),
            to_raw: String::new(),
            to_parts: empty_parts(),
            source_is_dir: false,
            source_is_itemfile: false,
            source_is_abstract_item: false,
        };
    };
    if only.is_abstract_item {
        let disp = only.display_name.as_deref().unwrap_or("item");
        let from_raw = format!("({disp})");
        let from_parts = PathParts {
            drv: String::new(),
            dir: String::new(),
            stem: disp.to_string(),
            ext: String::new(),
            windows_sep: false,
        };
        let mut to_parts = if req.relocate_tags.is_empty() {
            if let Some(def) = &only.default_to_path {
                split_path_with_mounts(def, false, mounts)
            } else {
                let mut base = req
                    .dest_dir
                    .as_ref()
                    .map(|d| {
                        let dir =
                            format_dir_on_commit(&d.to_string_lossy(), false);
                        split_path_with_mounts(&format!("/{dir}"), true, mounts)
                    })
                    .unwrap_or_else(empty_parts);
                if let Some(fname) = &only.default_filename {
                    let (stem, raw_ext) = split_filename(fname);
                    base.stem = stem;
                    base.ext = if raw_ext.is_empty() {
                        String::new()
                    } else {
                        format_ext_on_commit(&raw_ext)
                    };
                }
                base
            }
        } else {
            let mut base = empty_parts();
            if let Some(fname) = &only.default_filename {
                let (stem, raw_ext) = split_filename(fname);
                base.stem = stem;
                base.ext = if raw_ext.is_empty() {
                    String::new()
                } else {
                    format_ext_on_commit(&raw_ext)
                };
            }
            apply_relocate_tags_to_parts(&base, &req.relocate_tags, mounts)
        };
        if to_parts.drv.is_empty() && mounts.iter().any(|m| m == "/") {
            to_parts.drv = "/".to_string();
        }
        let to_raw = join_path(&to_parts, false);
        return InitialCardPaths {
            from_raw,
            from_parts,
            to_raw,
            to_parts,
            source_is_dir: false,
            source_is_itemfile: false,
            source_is_abstract_item: true,
        };
    }
    let from_raw = only.from_path.clone();
    let from_parts = split_path_with_mounts(&from_raw, false, mounts);
    let to_raw = if !req.relocate_tags.is_empty() {
        let to_parts = apply_relocate_tags_to_parts(
            &from_parts,
            &req.relocate_tags,
            mounts,
        );
        join_path(&to_parts, false)
    } else if let Some(def) = &only.default_to_path {
        def.clone()
    } else if let Some(dest_dir) = &req.dest_dir {
        let fname = display_basename(&only.from_path);
        dest_dir.join(fname).to_string_lossy().to_string()
    } else {
        only.from_path.clone()
    };
    let to_parts = split_path_with_mounts(&to_raw, false, mounts);
    InitialCardPaths {
        from_raw,
        from_parts,
        to_raw,
        to_parts,
        source_is_dir: only.is_dir,
        source_is_itemfile: only.is_itemfile,
        source_is_abstract_item: false,
    }
}

/// Build an interactive Path Card form wired to `modal`.
pub fn build_path_card_form(
    req: PathCardRequest,
    from_icon: Option<gtk::Widget>,
    to_icon: Option<gtk::Widget>,
    modal: &Modal,
) -> PathCardForm {
    let card_wrap = gtk::Overlay::new();
    card_wrap.add_css_class("path-card");
    card_wrap.set_hexpand(true);
    card_wrap.set_halign(gtk::Align::Fill);

    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.set_halign(gtk::Align::Fill);
    card.set_valign(gtk::Align::Start);
    card_wrap.set_child(Some(&card));

    let all_abstract_items = !req.sources.is_empty()
        && req.sources.iter().all(|s| s.is_abstract_item);
    let initial_op = if all_abstract_items {
        OpKind::Move
    } else {
        req.op
    };
    let (header, move_btn, copy_btn, back_btn) =
        build_header(req.show_back, initial_op);
    if all_abstract_items {
        copy_btn.set_sensitive(false);
        copy_btn.set_tooltip_text(Some("実ファイルがないためコピーできません"));
    }
    card.append(&header);

    let is_multi = req.sources.len() > 1;
    let from_card = build_mini_card(is_multi, req.sources.len(), from_icon);
    let to_card = build_mini_card(is_multi, req.sources.len(), to_icon);

    let dir_row_cards = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    dir_row_cards.add_css_class("decal-direction-cards");
    dir_row_cards.set_halign(gtk::Align::Center);
    let arrow = gtk::Label::new(Some("→"));
    arrow.add_css_class("decal-arrow-glyph");
    arrow.set_valign(gtk::Align::Center);
    dir_row_cards.append(&from_card.frame);
    dir_row_cards.append(&arrow);
    dir_row_cards.append(&to_card.frame);
    card.append(&dir_row_cards);

    let side_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    side_row.set_halign(gtk::Align::Center);
    let (from_lbl, to_lbl) = match req.op {
        OpKind::Move => ("From (移動元)", "To (移動先)"),
        OpKind::Copy => ("From (コピー元)", "To (コピー先)"),
    };
    let side_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let from_toggle = gtk::ToggleButton::with_label(from_lbl);
    from_toggle.add_css_class("path-side-toggle");
    from_toggle.add_css_class("path-side-left");
    side_group.add_widget(&from_toggle);
    let to_toggle = gtk::ToggleButton::with_label(to_lbl);
    to_toggle.add_css_class("path-side-toggle");
    to_toggle.add_css_class("path-side-right");
    side_group.add_widget(&to_toggle);
    to_toggle.set_group(Some(&from_toggle));
    to_toggle.set_active(true);
    side_row.append(&from_toggle);
    side_row.append(&to_toggle);
    card.append(&side_row);

    let path_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
    path_box.add_css_class("path-section-box");

    let drv_entry = make_part_entry(Some("/ またはマウントポイント"));
    drv_entry.set_widget_name("path-card-drv-entry");
    let dir_entry = make_part_entry(None);
    dir_entry.set_widget_name("path-card-dir-entry");
    let stem_entry = make_part_entry(None);
    stem_entry.set_widget_name("path-card-stem-entry");
    let ext_entry = make_part_entry(None);
    ext_entry.set_widget_name("path-card-ext-entry");
    let drv_cand_btn = gtk::Button::with_label("▾");
    drv_cand_btn.add_css_class("path-cand-menu");
    drv_cand_btn.set_tooltip_text(Some("drv / マウントポイント候補"));
    drv_cand_btn.set_cursor_from_name(Some("pointer"));

    let serial_group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    serial_group.add_css_class("path-serial-group");
    serial_group.set_hexpand(false);
    let serial_btn = gtk::ToggleButton::with_label("01");
    serial_btn.set_widget_name("path-card-serial-btn");
    serial_btn.add_css_class("path-serial-toggle");
    serial_btn.set_tooltip_text(Some("ファイル名に連番を付与（ON/OFF 切替）"));
    serial_btn.set_cursor_from_name(Some("pointer"));
    let serial_menu_btn = gtk::Button::with_label("▾");
    serial_menu_btn.add_css_class("path-serial-menu");
    serial_menu_btn.set_tooltip_text(Some("連番の形式を選択"));
    serial_menu_btn.set_cursor_from_name(Some("pointer"));
    serial_group.append(&serial_btn);
    serial_group.append(&serial_menu_btn);

    let caption_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let trailing_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let parts_col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    parts_col.append(&build_part_row(
        "drv",
        &drv_entry,
        Some(&drv_cand_btn),
        &caption_group,
        &trailing_group,
    ));
    parts_col.append(&build_part_row(
        "dir",
        &dir_entry,
        None::<&gtk::Widget>,
        &caption_group,
        &trailing_group,
    ));
    parts_col.append(&build_part_row(
        "name",
        &stem_entry,
        Some(&serial_group),
        &caption_group,
        &trailing_group,
    ));
    parts_col.append(&build_part_row(
        "ext",
        &ext_entry,
        None::<&gtk::Widget>,
        &caption_group,
        &trailing_group,
    ));
    path_box.append(&parts_col);

    let full_pair = gtk::Box::new(gtk::Orientation::Vertical, 4);
    full_pair.add_css_class("path-full-pair");

    let from_full_tag = gtk::Label::new(Some("From"));
    from_full_tag.add_css_class("path-full-tag");
    from_full_tag.set_halign(gtk::Align::Start);
    from_full_tag.set_valign(gtk::Align::Center);
    from_full_tag.set_xalign(0.0);

    let from_full_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    from_full_slot.set_hexpand(true);
    let from_preview_lbl = gtk::Label::new(None);
    from_preview_lbl.add_css_class("path-full-preview");
    from_preview_lbl.set_wrap(true);
    from_preview_lbl.set_wrap_mode(pango::WrapMode::Char);
    from_preview_lbl.set_halign(gtk::Align::Start);
    from_preview_lbl.set_xalign(0.0);
    from_preview_lbl.set_hexpand(true);
    from_full_slot.append(&from_preview_lbl);

    let full_arrow = gtk::Label::new(Some("→"));
    full_arrow.add_css_class("path-full-arrow");
    full_arrow.set_xalign(0.5);
    full_arrow.set_valign(gtk::Align::Center);

    let from_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    from_line.set_margin_start(12);
    from_line.append(&from_full_tag);
    from_line.append(&from_full_slot);

    let to_full_tag = gtk::Label::new(Some("To"));
    to_full_tag.add_css_class("path-full-tag");
    to_full_tag.set_halign(gtk::Align::Start);
    to_full_tag.set_valign(gtk::Align::Center);
    to_full_tag.set_xalign(0.0);

    let to_full_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    to_full_slot.set_hexpand(true);
    let to_preview_lbl = gtk::Label::new(None);
    to_preview_lbl.add_css_class("path-full-preview");
    to_preview_lbl.set_wrap(true);
    to_preview_lbl.set_wrap_mode(pango::WrapMode::Char);
    to_preview_lbl.set_halign(gtk::Align::Start);
    to_preview_lbl.set_xalign(0.0);
    to_preview_lbl.set_hexpand(true);
    to_full_slot.append(&to_preview_lbl);

    let to_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    to_line.set_margin_start(16);
    to_line.append(&full_arrow);
    to_line.append(&to_full_tag);
    to_line.append(&to_full_slot);

    let full_entry = WrappingEntry::new("decal-query-entry");
    full_entry.view.set_widget_name("path-card-full-entry");

    let multi_area = gtk::Box::new(gtk::Orientation::Vertical, 2);
    multi_area.add_css_class("path-multi-area");
    multi_area.set_visible(false);

    let multi_common_lbl = gtk::Label::new(None);
    multi_common_lbl.add_css_class("path-multi-common");
    multi_common_lbl.set_halign(gtk::Align::Start);
    multi_common_lbl.set_xalign(0.0);
    multi_common_lbl.set_hexpand(true);

    let multi_header_sep = gtk::Separator::new(gtk::Orientation::Vertical);
    multi_header_sep.add_css_class("path-multi-sep");
    multi_header_sep.set_valign(gtk::Align::Fill);

    let multi_all_glyph = gtk::Label::new(None);
    multi_all_glyph.add_css_class("path-multi-check-box");
    multi_all_glyph.set_size_request(14, 14);
    multi_all_glyph.set_halign(gtk::Align::Center);
    multi_all_glyph.set_valign(gtk::Align::Center);
    multi_all_glyph.set_xalign(0.5);
    multi_all_glyph.set_yalign(0.5);

    let multi_all_check = gtk::Button::new();
    multi_all_check.add_css_class("path-multi-check");
    multi_all_check.set_halign(gtk::Align::Center);
    multi_all_check.set_valign(gtk::Align::Center);
    multi_all_check.set_cursor_from_name(Some("pointer"));
    multi_all_check.set_child(Some(&multi_all_glyph));

    let multi_header_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    multi_header_row.add_css_class("path-multi-header");
    multi_header_row.set_margin_end(4);
    multi_header_row.append(&multi_common_lbl);
    multi_header_row.append(&multi_header_sep);
    multi_header_row.append(&multi_all_check);

    let multi_rows_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    multi_rows_box.set_margin_end(4);
    let multi_scroll = gtk::ScrolledWindow::builder()
        .propagate_natural_height(true)
        .max_content_height(150)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .overlay_scrolling(false)
        .child(&multi_rows_box)
        .build();
    multi_scroll.add_css_class("path-multi-scroll");

    multi_area.append(&multi_header_row);
    multi_area.append(&multi_scroll);

    full_pair.append(&from_line);
    full_pair.append(&to_line);
    full_pair.append(&multi_area);
    path_box.append(&full_pair);
    card.append(&path_box);

    let checklist = gtk::Box::new(gtk::Orientation::Vertical, 4);
    checklist.add_css_class("path-checklist");
    let extra_err_row = PassiveCheckRow::new(true);
    extra_err_row.root.set_visible(false);
    let from_row = PassiveCheckRow::new(false);
    let conflict_slot = ConflictSlot::new();
    let dir_slot = CheckSlot::new(false);
    let outside_index_row = InteractiveCheckRow::new(false);
    let outside_index_jump_btn = make_jump_btn();
    let outside_index_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    outside_index_box.add_css_class("path-check-hl-base");
    outside_index_box.set_halign(gtk::Align::Fill);
    outside_index_box.set_visible(false);
    outside_index_box.append(&outside_index_row.btn);
    outside_index_box.append(&outside_index_jump_btn);
    let replaced_row = InlineChoiceRow::new(
        &[
            (PathReplacedChoice::Refresh, "indexを更新"),
            (PathReplacedChoice::Ignore, "無視して続行"),
        ],
        "します",
    );
    replaced_row.root.set_visible(false);
    let inherit_slot = CheckSlot::new(true);
    inherit_slot
        .toggle_row
        .btn
        .set_widget_name("path-card-inherit-btn");

    checklist.append(&extra_err_row.root);
    checklist.append(&from_row.root);
    checklist.append(&conflict_slot.root);
    checklist.append(&dir_slot.root);
    checklist.append(&outside_index_box);
    checklist.append(&replaced_row.root);
    checklist.append(&inherit_slot.root);
    let skipped_note = (req.skipped_non_file > 0).then(|| {
        let note = gtk::Label::new(Some(&format!(
            "※ 実ファイルのない {} 件は対象外",
            req.skipped_non_file
        )));
        note.add_css_class("path-check-note");
        note.set_halign(gtk::Align::Start);
        checklist.append(&note);
        note
    });
    card.append(&checklist);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    actions.add_css_class("modal-actions-row");
    actions.set_halign(gtk::Align::Center);
    let cancel_btn = gtk::Button::with_label("キャンセル");
    cancel_btn.set_widget_name("path-card-cancel-btn");
    cancel_btn.add_css_class("modal-cancel-btn");
    let confirm_btn = gtk::Button::with_label("移動");
    confirm_btn.set_widget_name("path-card-confirm-btn");
    confirm_btn.add_css_class("modal-confirm-btn");
    actions.append(&cancel_btn);
    actions.append(&confirm_btn);
    card.append(&actions);

    let mounts = req.env.drv_candidates();
    let init = initial_state(&req, &mounts);
    let source_paths_owned: Vec<String> =
        req.sources.iter().map(|s| s.from_path.clone()).collect();
    let source_abstract_flags: Vec<bool> =
        req.sources.iter().map(|s| s.is_abstract_item).collect();
    let source_display_names: Vec<Option<String>> =
        req.sources.iter().map(|s| s.display_name.clone()).collect();
    let source_default_filenames: Vec<Option<String>> = req
        .sources
        .iter()
        .map(|s| s.default_filename.clone())
        .collect();
    let to_overrides = vec![None; source_paths_owned.len()];
    let row_included = vec![true; source_paths_owned.len()];
    let init_preflight = PreflightState {
        hard_error: None,
        no_change: false,
        show_dir_row: true,
        from_ok: true,
        from_label: String::new(),
        extra_error_message: None,
        conflict_kind: None,
        conflict_count: 0,
        conflict_key: None,
        conflict_prefix: String::new(),
        conflict_label: String::new(),
        missing_dir_key: None,
        dir_label: String::new(),
        outside_index_key: None,
        replaced_key: None,
        is_multi: false,
        multi_items: vec![],
    };
    let dir_completion = DirCompletion::new(&card_wrap);
    let floating_menu = FloatingMenu::new(&card_wrap);
    let state = Rc::new(CardState {
        env: req.env,
        on_refresh: req.on_refresh,
        refreshed_paths: RefCell::new(Vec::new()),
        sources: req.sources,
        is_multi,
        dir_only: false,
        source_is_dir: init.source_is_dir,
        source_is_itemfile: init.source_is_itemfile,
        source_is_abstract_item: init.source_is_abstract_item,
        all_abstract_items,
        source_paths: RefCell::new(source_paths_owned),
        source_abstract_flags,
        source_display_names,
        source_default_filenames,
        to_overrides: RefCell::new(to_overrides),
        row_included: RefCell::new(row_included),
        active_side: Cell::new(EditSide::To),
        op: Cell::new(initial_op),
        from_parts: RefCell::new(init.from_parts),
        to_parts: RefCell::new(init.to_parts),
        from_raw: RefCell::new(init.from_raw),
        to_raw: RefCell::new(init.to_raw),
        consent: RefCell::default(),
        preflight: RefCell::new(init_preflight),
        syncing: Cell::new(false),
        inherit_tags: Cell::new(true),
        serial_mode: Cell::new(false),
        serial_sep: Cell::new(SerialSep::None),
        serial_sep_manual: Cell::new(false),
        saved_to_stem: RefCell::new(None),
        initial_focus: req.initial_focus,
        initial_width: Cell::new(CARD_MIN_WIDTH),
        modal: modal.downgrade(),
        card_wrap: card_wrap.clone(),
        floating_menu,
        from_card,
        to_card,
        from_toggle,
        to_toggle,
        drv_entry,
        drv_cand_btn: drv_cand_btn.clone(),
        dir_entry,
        dir_completion,
        stem_entry,
        ext_entry,
        serial_group,
        serial_btn,
        serial_menu_btn,
        full_entry,
        from_line,
        to_line,
        from_full_slot,
        to_full_slot,
        from_preview_lbl,
        to_preview_lbl,
        full_arrow,
        multi_area,
        multi_header_row,
        multi_common_lbl,
        multi_all_check,
        multi_all_glyph,
        multi_scroll,
        multi_rows_box,
        multi_row_widgets: RefCell::new(Vec::new()),
        multi_display_key: RefCell::new(Vec::new()),
        multi_common_dir: RefCell::new(None),
        multi_single_line: Cell::new(true),
        editing_multi_row: Cell::new(None),
        summary_issue_rep_idx: Cell::new(0),
        jump_state: Cell::new(None),
        checklist_box: checklist,
        skipped_note,
        from_row,
        extra_err_row,
        conflict_slot,
        dir_slot,
        outside_index_box,
        outside_index_row,
        outside_index_jump_btn,
        replaced_row,
        inherit_slot,
        confirm_btn,
        back_btn,
    });
    state.load_active_into_entries();
    state.refresh_all();
    if should_default_serial_on(
        &state.preflight.borrow(),
        &state.to_parts.borrow(),
    ) {
        state.set_serial_mode(true);
    }
    let init_w =
        compute_auto_card_width(compute_initial_max_display_chars(&state));
    state.initial_width.set(init_w);
    let st_w = Rc::downgrade(&state);
    let left_resize = attach_card_edge_resize(&card_wrap, &st_w, false);
    let right_resize = attach_card_edge_resize(&card_wrap, &st_w, true);
    card_wrap.add_overlay(&left_resize);
    card_wrap.add_overlay(&right_resize);

    wire_card_events(&state, &move_btn, &copy_btn, &cancel_btn, &drv_cand_btn);

    PathCardForm {
        root: card_wrap,
        state,
    }
}
