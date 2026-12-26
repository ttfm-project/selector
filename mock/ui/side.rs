mod cut;
mod finder;
mod listing;
mod modes;
mod rubberband;
mod selection;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use self::cut::{build_cut_chip, CutEntry, CutKind};
use self::finder::{
    clear_window_focus, finder_has_focus, should_clear_finder_focus, Finder,
};
use self::listing::{
    chip_wrap, sync_wrap_compaction, wire_wrap_compaction,
    AttachedCollapseState, Listing, ListingKey,
};
use self::modes::{ModeControllerInit, SideModeController};
use self::rubberband::{attach_rubberband, SideRubberband};
use self::selection::{
    selectable_tag_chip, tag_chip_label, ChipEntry, TagChipSpec,
    TagSelectionController, TypeChipEntry, TypeSelectionController,
};
use super::dnd::{self, Origin, Payload, Zone};
use super::stage::StagePane;
use super::tag_editor::TagInlineEditor;
use super::wrap_box::WrapBox;
use super::{
    clear, on_click, scrolled, set_class, tag_menu, type_menu, Ctx, Tx,
};
use crate::app::Msg;
use crate::model::db::{TagFilter, TypeEntry, TAG_PAGE};
use crate::model::query::{QueryChipStates, QueryFunc};
pub use crate::model::side_mode::ClickMods;
use crate::model::side_mode::{
    attached_types_for_filter, can_attach_wanted, filter_heading_text,
    selected_tags_heading, selected_types_heading,
    sort_attached_tags_for_filter, type_chip_text,
};
use crate::model::stage::{StageShelf, TagSelection, TypeSelection};
use crate::model::tags::{
    can_delete_library_tag, can_replace_tag, can_untag, definable_tag,
    definable_type, format_tag_display, format_tag_label, is_meta_wildcard_tag,
};
#[cfg(test)]
pub use crate::model::ui_prefs::ClickMode;
use crate::model::ui_prefs::ClickModePrefs;

pub(super) fn tag_chip_classes(
    tag: &TypedTag,
    removable: bool,
) -> (&'static str, bool) {
    if is_meta_wildcard_tag(tag) {
        return ("tag-chip-forbidden", false);
    }
    let editable = can_replace_tag(&tag.tag_type());
    if !editable && !removable {
        ("tag-chip-forbidden", false)
    } else {
        ("tag-chip", !removable)
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Tags,
    Types,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideAddKind {
    Attach,
    CreateTag,
    CreateType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagList {
    User,
    System,
    Bottom,
    SystemOpened,
}

fn replaced<T: PartialEq>(shown: &RefCell<T>, next: T) -> bool {
    let changed = *shown.borrow() != next;
    if changed {
        shown.replace(next);
    }
    changed
}

fn page(content: &[&gtk::Widget]) -> gtk::ScrolledWindow {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for widget in content {
        list.append(*widget);
    }
    scrolled(&list, false)
}

fn load_at_bottom(page: &gtk::ScrolledWindow, ctx: &Ctx, list: TagList) {
    let tx = ctx.tx.clone();
    page.connect_edge_reached(move |_, edge| {
        if edge == gtk::PositionType::Bottom {
            tx.emit(Msg::MoreTags(list));
        }
    });
}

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

fn build_trash_button(tx: &Tx) -> gtk::Button {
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

struct AddButton {
    button: gtk::Button,
    wanted: Rc<RefCell<String>>,
    shown: RefCell<(String, u64)>,
}

impl AddButton {
    fn new(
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

    fn set_state(&self, text: &str, visible: bool) {
        self.button.set_visible(visible);
        self.button.set_label(&format!("+ ({text})"));
        *self.wanted.borrow_mut() = text.to_string();
    }

    fn update(&self, text: &str, epoch: u64, show: impl FnOnce(&str) -> bool) {
        let key = (text.to_string(), epoch);
        if replaced(&self.shown, key) {
            self.set_state(text, show(text));
        }
    }
}

#[derive(Default, PartialEq)]
enum ShownAttached {
    #[default]
    Empty,
    Tags(usize, Vec<(TypedTag, usize)>),
    Types(usize, Vec<TypeEntry>),
}

pub struct Side {
    pub inspector: gtk::Box,
    pub stage: gtk::Box,
    ctx: Ctx,
    modes: SideModeController,
    trash: gtk::Button,
    cut_type_box: gtk::Box,
    cut_types_flow: WrapBox,
    cut_types: RefCell<Vec<CutEntry>>,
    next_cut_id: Cell<u64>,
    filter_box: gtk::Box,
    filter_heading: gtk::Label,
    selected_tag_overlay: gtk::Overlay,
    selected_tag_box: gtk::Box,
    selected_tag_section: gtk::Expander,
    attached_collapse: Rc<AttachedCollapseState>,
    attached: WrapBox,
    attached_chips: RefCell<Vec<ChipEntry>>,
    attached_keys: Rc<RefCell<Vec<TypedTag>>>,
    create_attach: AddButton,
    attached_type_chips: RefCell<Vec<TypeChipEntry>>,
    attached_type_keys: RefCell<Vec<TagType>>,
    finder: Finder,
    floating_editor_slot: gtk::Box,
    editing: Rc<RefCell<Option<TagInlineEditor>>>,
    create_tag: AddButton,
    create_type: AddButton,
    tags: Listing,
    system: Listing,
    system_section: gtk::Expander,
    shown_attached: RefCell<ShownAttached>,
    last_inspector: RefCell<(usize, Vec<(TypedTag, usize)>)>,
    epoch: Cell<u64>,
    tags_scroll: gtk::ScrolledWindow,
    tags_width: Rc<Cell<i32>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
    tag_ctrl: Rc<TagSelectionController>,
    type_ctrl: Rc<TypeSelectionController>,
    stage_pane: Rc<StagePane>,
}

impl Side {
    pub fn new(ctx: &Ctx) -> Self {
        let tx = &ctx.tx;
        let attached = chip_wrap();
        attached.set_margin_top(6);
        let selected_tag_section = gtk::Expander::new(None);
        selected_tag_section.set_widget_name("selected-tags-expander");
        selected_tag_section.set_expanded(true);
        selected_tag_section.set_child(Some(&attached));
        let create_attach = AddButton::new(
            "side-add-attach",
            "選択アイテムへ付与",
            SideAddKind::Attach,
            tx,
        );
        let selected_tag_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        selected_tag_box.set_widget_name("selected-tags-frame");
        selected_tag_box.add_css_class("selected-tags-frame");
        selected_tag_box.set_visible(false);
        selected_tag_box.append(&create_attach.button);
        selected_tag_box.append(&selected_tag_section);
        dnd::drop_target(&selected_tag_box, tx, || Zone::SideSelected);

        let attached_toggle_btn = gtk::Button::new();
        attached_toggle_btn.set_widget_name("selected-tags-toggle");
        attached_toggle_btn.add_css_class("selected-tags-toggle");
        attached_toggle_btn.set_halign(gtk::Align::Center);
        attached_toggle_btn.set_valign(gtk::Align::End);
        attached_toggle_btn.set_visible(false);

        let selected_tag_overlay = gtk::Overlay::new();
        selected_tag_overlay.set_visible(false);
        selected_tag_overlay.set_child(Some(&selected_tag_box));
        selected_tag_overlay.add_overlay(&attached_toggle_btn);
        selected_tag_overlay.set_measure_overlay(&attached_toggle_btn, false);

        let cut_types_flow = chip_wrap();
        let cut_heading =
            gtk::Label::new(Some("切り取り (ドラッグ / クリックで使用)"));
        cut_heading.add_css_class("stage-section-label");
        cut_heading.set_halign(gtk::Align::Start);
        let cut_type_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        cut_type_box.set_widget_name("cut-types-frame");
        cut_type_box.add_css_class("cut-types-frame");
        cut_type_box.set_visible(false);
        cut_type_box.append(&cut_heading);
        cut_type_box.append(&cut_types_flow);

        let tags = Listing::new(ctx, TagList::User);
        let system = Listing::new(ctx, TagList::System);
        let system_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        system_box.append(&system.flow);
        system_box.append(&system.more);
        let system_section = gtk::Expander::new(Some("システム"));
        system_section.set_widget_name("system-tags-expander");
        system_section.set_child(Some(&system_box));
        // Expand before connecting notify so construction avoids extra emit.
        system_section.set_expanded(true);
        let opened = tx.clone();
        system_section.connect_expanded_notify(move |section| {
            if section.is_expanded() {
                opened.emit(Msg::MoreTags(TagList::SystemOpened));
            }
        });
        let finder = Finder::new(tx);
        let create_tag = AddButton::new(
            "side-add-tag",
            "新しいタグを作成",
            SideAddKind::CreateTag,
            tx,
        );
        let create_type = AddButton::new(
            "side-add-type",
            "新しい Type を作成",
            SideAddKind::CreateType,
            tx,
        );

        let query_chips = Rc::new(RefCell::new(QueryChipStates::default()));
        let tag_sel = Rc::new(RefCell::new(TagSelection::default()));
        let type_sel = Rc::new(RefCell::new(TypeSelection::default()));
        let tag_last_emitted: Rc<RefCell<Vec<TypedTag>>> = Rc::default();
        let type_last_emitted: Rc<RefCell<Vec<TagType>>> = Rc::default();
        let attached_keys = Rc::new(RefCell::new(Vec::new()));
        let tag_chips: Rc<RefCell<Vec<ChipEntry>>> = Rc::default();
        let type_chips: Rc<RefCell<Vec<TypeChipEntry>>> = Rc::default();

        let modes = SideModeController::new(ModeControllerInit {
            ctx: ctx.clone(),
            finder: finder.clone(),
            query_chips: query_chips.clone(),
            tag_sel: tag_sel.clone(),
            type_sel: type_sel.clone(),
            tag_last_emitted: tag_last_emitted.clone(),
            type_last_emitted: type_last_emitted.clone(),
            tag_chips: tag_chips.clone(),
            type_chips: type_chips.clone(),
        });

        let tag_ctrl = Rc::new(TagSelectionController {
            ctx: ctx.clone(),
            selection: tag_sel,
            anchor: Rc::default(),
            last_emitted: tag_last_emitted,
            chips: tag_chips,
            query_chips: query_chips.clone(),
            finder: finder.clone(),
            modes: modes.clone(),
        });
        let type_ctrl = Rc::new(TypeSelectionController {
            ctx: ctx.clone(),
            selection: type_sel,
            anchor: Rc::default(),
            last_emitted: type_last_emitted,
            chips: type_chips,
            query_chips: query_chips.clone(),
            finder: finder.clone(),
            modes: modes.clone(),
        });

        let trash = build_trash_button(tx);

        let filter_heading = gtk::Label::new(None);
        filter_heading.set_widget_name("side-filter-heading");
        filter_heading.add_css_class("filter-results-heading");
        filter_heading.set_halign(gtk::Align::Start);
        filter_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        filter_heading.set_visible(false);

        let header_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        header_spacer.set_hexpand(true);
        let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        header_row.append(modes.type_toggle());
        header_row.append(modes.click_button());
        header_row.append(modes.func_button());
        header_row.append(modes.random_button());
        header_row.append(modes.clear_button());
        header_row.append(&filter_heading);
        header_row.append(&header_spacer);
        header_row.append(&trash);

        let filter_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        filter_box.set_widget_name("side-filter-frame");
        let floating_editor_slot =
            gtk::Box::new(gtk::Orientation::Horizontal, 0);
        floating_editor_slot.set_widget_name("side-floating-tag-editor");
        floating_editor_slot.add_css_class("tag-chip");
        floating_editor_slot.add_css_class("tag-chip-editing");
        floating_editor_slot.set_halign(gtk::Align::Start);
        floating_editor_slot.set_visible(false);
        filter_box.append(&header_row);
        filter_box.append(&selected_tag_overlay);
        filter_box.append(&floating_editor_slot);
        filter_box.append(&create_tag.button);
        filter_box.append(&create_type.button);
        filter_box.append(&tags.flow);
        filter_box.append(&tags.more);
        filter_box.append(&system_section);

        let tags_scroll =
            page(&[cut_type_box.upcast_ref(), filter_box.upcast_ref()]);
        load_at_bottom(&tags_scroll, ctx, TagList::Bottom);

        let tags_page = attach_rubberband(
            &tags_scroll,
            SideRubberband {
                modes: modes.downgrade(),
                tag_base: Rc::default(),
                type_base: Rc::default(),
                tag_ctrl: Rc::downgrade(&tag_ctrl),
                type_ctrl: Rc::downgrade(&type_ctrl),
            },
        );
        let tags_width = Rc::new(Cell::new(0));
        wire_wrap_compaction(&tags_scroll, &tag_ctrl.chips, &tags_width);
        let attached_collapse = Rc::new(AttachedCollapseState {
            tags_scroll: tags_scroll.clone(),
            selected_tag_box: selected_tag_box.clone(),
            selected_tag_section: selected_tag_section.clone(),
            create_attach_btn: create_attach.button.clone(),
            attached: attached.clone(),
            toggle_btn: attached_toggle_btn.clone(),
            expanded: Rc::new(Cell::new(false)),
        });
        let collapse_btn = Rc::downgrade(&attached_collapse);
        attached_toggle_btn.connect_clicked(move |_| {
            if let Some(collapse_btn) = collapse_btn.upgrade() {
                collapse_btn.expanded.set(!collapse_btn.expanded.get());
                collapse_btn.sync();
            }
        });
        let collapse_h = Rc::downgrade(&attached_collapse);
        tags_scroll.hadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                if let Some(collapse_h) = collapse_h.upgrade() {
                    collapse_h.sync();
                }
            },
        );
        let collapse_v = Rc::downgrade(&attached_collapse);
        tags_scroll.vadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                if let Some(collapse_v) = collapse_v.upgrade() {
                    collapse_v.sync();
                }
            },
        );
        let (sc_exp, ch_exp, lw_exp, collapse_exp) = (
            tags_scroll.downgrade(),
            Rc::downgrade(&tag_ctrl.chips),
            Rc::downgrade(&tags_width),
            Rc::downgrade(&attached_collapse),
        );
        selected_tag_section.connect_expanded_notify(move |section| {
            if section.is_expanded() {
                if let (Some(sc), Some(ch), Some(lw)) =
                    (sc_exp.upgrade(), ch_exp.upgrade(), lw_exp.upgrade())
                {
                    sync_wrap_compaction(&sc, &ch.borrow(), &lw, true);
                }
            }
            if let Some(collapse_exp) = collapse_exp.upgrade() {
                collapse_exp.sync();
            }
        });

        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 6);
        inspector.set_size_request(280, -1);
        inspector.set_margin_start(12);
        finder.root.set_margin_top(6);
        inspector.append(&finder.root);
        inspector.append(&tags_page);
        dnd::drop_target(&inspector, tx, || Zone::Side);

        let editing: Rc<RefCell<Option<TagInlineEditor>>> = Rc::default();
        let unfocus = gtk::GestureClick::new();
        unfocus.set_button(0);
        unfocus.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (f_input, f_root, ed_click, panel_click) = (
            finder.input.entry.downgrade(),
            finder.root.downgrade(),
            editing.clone(),
            ctx.panel.clone(),
        );
        unfocus.connect_pressed(move |gesture, _, x, y| {
            let picked = gesture
                .widget()
                .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
            let active_ed = ed_click.borrow().clone();
            if let Some(ed) = active_ed {
                let inside_ed = picked.as_ref().is_some_and(|w| {
                    *w == *ed.root.upcast_ref::<gtk::Widget>()
                        || w.is_ancestor(&ed.root)
                        || panel_click.is_inside_card(w)
                });
                if !inside_ed {
                    ed.cancel();
                }
            }
            let (Some(f_input), Some(f_root)) =
                (f_input.upgrade(), f_root.upgrade())
            else {
                return;
            };
            if !finder_has_focus(&f_input) {
                return;
            }
            if should_clear_finder_focus(picked.as_ref(), &f_input) {
                clear_window_focus(&f_root);
            }
        });
        inspector.add_controller(unfocus);

        let stage_pane = StagePane::new(ctx);
        Self {
            inspector,
            stage: stage_pane.root.clone(),
            ctx: ctx.clone(),
            modes,
            trash,
            cut_type_box,
            cut_types_flow,
            cut_types: RefCell::default(),
            next_cut_id: Cell::new(0),
            filter_box,
            filter_heading,
            selected_tag_overlay,
            selected_tag_box,
            selected_tag_section,
            attached_collapse,
            attached,
            attached_chips: RefCell::default(),
            attached_keys,
            create_attach,
            attached_type_chips: RefCell::default(),
            attached_type_keys: RefCell::default(),
            finder,
            floating_editor_slot,
            editing,
            create_tag,
            create_type,
            tags,
            system,
            system_section,
            shown_attached: RefCell::default(),
            last_inspector: RefCell::default(),
            epoch: Cell::new(0),
            tags_scroll,
            tags_width,
            query_chips,
            tag_ctrl,
            type_ctrl,
            stage_pane,
        }
    }

    pub fn bind_modifier_keys(&self, window: &impl IsA<gtk::Widget>) {
        self.modes.bind_modifier_keys(window);
    }

    pub fn is_focused(&self) -> bool {
        self.modes.is_focused()
    }

    pub fn set_preview_readonly(&self, readonly: bool) {
        dnd::set_drag_blocked(readonly);
        set_class(&self.inspector, "side-preview-readonly", readonly);
        if !self.modes.set_preview_readonly(readonly) {
            return;
        }
        if readonly {
            self.tag_ctrl.clear_focus_selection();
            self.type_ctrl.clear_focus_selection();
        }
        self.modes.sync_func_sensitivity();
        self.refresh_inspector_view();
        self.modes.sync_clear();
    }

    pub fn set_focused(&self, focused: bool) {
        dnd::set_focus_active(focused);
        if self.modes.set_focus_active(focused).is_none() {
            return;
        }
        self.cancel_inline_edit();
        self.tag_ctrl.clear_anchor();
        self.type_ctrl.clear_anchor();
        if focused {
            self.tag_ctrl.clear_focus_selection();
            self.type_ctrl.clear_focus_selection();
        } else {
            self.selected_tag_section.set_expanded(true);
            self.attached_collapse.collapse();
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        }
        self.modes.sync_click_visual();
        self.modes.sync_type_toggle();
        self.modes.sync_clear();
    }

    pub fn apply_click_mode_prefs(&self, prefs: ClickModePrefs) {
        self.modes.apply_prefs(prefs);
    }

    pub fn current_func(&self) -> QueryFunc {
        self.modes.current_func()
    }

    pub fn consume_func_oneshot(&self) {
        self.modes.consume_func_oneshot();
    }

    pub fn sync_query_chips(&self, states: &QueryChipStates) {
        *self.query_chips.borrow_mut() = states.clone();
        if !self.modes.is_focused() {
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        } else {
            self.modes.sync_clear();
        }
    }

    pub fn bind_stage_container(&self, container: &impl IsA<gtk::Widget>) {
        self.stage_pane.bind_container(container);
    }

    #[cfg(test)]
    pub(crate) fn is_stage_expanded(&self) -> bool {
        self.stage_pane.is_expanded()
    }

    #[cfg(test)]
    pub fn tab(&self) -> SideTab {
        if self.modes.is_type_mode() {
            SideTab::Types
        } else {
            SideTab::Tags
        }
    }

    pub fn has_tag_selection(&self) -> bool {
        !self.tag_ctrl.selection.borrow().is_empty()
    }

    pub fn clear_tag_selection(&self) {
        self.tag_ctrl.clear_selection();
    }

    pub fn has_type_selection(&self) -> bool {
        !self.type_ctrl.selection.borrow().is_empty()
    }

    pub fn clear_type_selection(&self) {
        self.type_ctrl.clear_selection();
    }

    pub fn clear_finder(&self) {
        self.finder.reset();
    }

    #[cfg(test)]
    pub fn has_finder_filter(&self) -> bool {
        self.finder.has_any_filter()
    }

    pub fn is_finder_pinned(&self) -> bool {
        self.finder.is_pinned()
    }

    #[cfg(test)]
    pub(crate) fn set_finder_pinned(&self, pinned: bool) {
        self.finder.set_pinned(pinned);
    }

    pub fn clear_finder_if_unpinned(&self) -> bool {
        if !self.is_finder_pinned() && self.finder.has_any_filter() {
            self.finder.reset_quiet();
            self.refresh_inspector_view();
            return true;
        }
        false
    }

    fn sync_filter_frames(&self) {
        let raw = self.finder.raw_text();
        let heading = filter_heading_text(&raw, &self.finder.filter());
        set_class(&self.filter_box, "filter-results-frame", heading.is_some());
        self.filter_heading.set_visible(heading.is_some());
        if let Some(text) = heading {
            self.filter_heading.set_text(&text);
        }
    }

    fn show_create_buttons(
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

    fn attached_chip(&self, tag: &TypedTag, count: usize, of: usize) {
        let tag_type = tag.tag_type();
        let removable = can_untag(&tag_type);
        let (base_class, unremovable) = tag_chip_classes(tag, removable);
        let prefix = format!("{tag_type}:");
        let label_text = format_tag_label(tag);
        let display = format_tag_display(tag);
        let suffix = (count < of).then(|| format!(" ({count}/{of})"));
        let text = match &suffix {
            Some(tail) => format!("{display}{tail}"),
            None => display,
        };
        let shown_text = self.modes.effective_func().display_chip(&text);
        let attached = selectable_tag_chip(
            TagChipSpec {
                prefix: Some(&prefix),
                label_text: &label_text,
                suffix: suffix.as_deref(),
                full_display: &shown_text,
                tooltip: &shown_text,
                base_class,
                tag,
                origin: Origin::Inspector,
            },
            &self.tag_ctrl,
            &self.attached_keys,
        );
        let root = &attached.root;
        set_class(root, "tag-chip-unremovable", unremovable);
        let zone = Zone::Chip(tag.clone(), Origin::Inspector);
        dnd::drop_target(root, &self.ctx.tx, move || zone.clone());
        tag_menu(root, &self.ctx, tag.clone(), Origin::Inspector, removable);
        self.attached.append(root);
        self.attached_chips.borrow_mut().push(ChipEntry {
            tag: tag.clone(),
            compact: attached,
            base_class,
            base_display: text.clone(),
            base_tooltip: text,
        });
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

    fn type_chip(&self, flow: &WrapBox, entry: &TypeEntry) -> TypeChipEntry {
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
            if func != crate::model::query::QueryFunc::Id {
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

    fn rebuild_tag_chips(&self) {
        let mut all = self.tag_ctrl.chips.borrow_mut();
        all.clear();
        all.extend(self.attached_chips.borrow().iter().cloned());
        all.extend(self.tags.chips.borrow().iter().cloned());
        all.extend(self.system.chips.borrow().iter().cloned());
    }

    fn rebuild_type_chips(&self) {
        let mut all = self.type_ctrl.chips.borrow_mut();
        all.clear();
        all.extend(self.attached_type_chips.borrow().iter().cloned());
        all.extend(self.tags.type_chips.borrow().iter().cloned());
        all.extend(self.system.type_chips.borrow().iter().cloned());
    }

    fn sync_tag_compaction(&self) {
        sync_wrap_compaction(
            &self.tags_scroll,
            &self.tag_ctrl.chips.borrow(),
            &self.tags_width,
            true,
        );
        let (sc, ch, lw) = (
            self.tags_scroll.clone(),
            self.tag_ctrl.chips.clone(),
            self.tags_width.clone(),
        );
        glib::idle_add_local_once(move || {
            sync_wrap_compaction(&sc, &ch.borrow(), &lw, true);
        });
    }

    fn find_chip_for_edit(
        &self,
        tag: &TypedTag,
        origin: Origin,
    ) -> Option<super::identicon::CompactTagChip> {
        let find_in = |chips: &RefCell<Vec<ChipEntry>>| {
            chips
                .borrow()
                .iter()
                .find(|e| &e.tag == tag)
                .map(|e| e.compact.clone())
        };
        match origin {
            Origin::Inspector => find_in(&self.attached_chips),
            _ => find_in(&self.tags.chips)
                .or_else(|| find_in(&self.system.chips))
                .or_else(|| find_in(&self.attached_chips)),
        }
    }

    #[cfg(test)]
    pub fn is_editing_tag(&self) -> bool {
        self.editing.borrow().is_some()
    }

    pub fn cancel_inline_edit(&self) {
        let active = self.editing.borrow_mut().take();
        if let Some(ed) = active {
            ed.cancel();
        }
    }

    pub fn start_inline_edit(&self, tag: &TypedTag, origin: Origin) -> bool {
        if self.modes.is_preview_readonly()
            || is_meta_wildcard_tag(tag)
            || !can_replace_tag(&tag.tag_type())
        {
            return false;
        }
        self.cancel_inline_edit();
        let chip = self.find_chip_for_edit(tag, origin);
        let editing_ref = Rc::downgrade(&self.editing);
        let slot = self.floating_editor_slot.clone();
        let chip_finish = chip.clone();
        let finish: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(ed_cell) = editing_ref.upgrade() {
                ed_cell.borrow_mut().take();
            }
            if let Some(c) = &chip_finish {
                c.set_inline_editor(None);
            }
            clear(&slot);
            slot.set_visible(false);
        });
        let editor =
            TagInlineEditor::new(&self.ctx, tag.clone(), origin, finish);
        if let Some(c) = chip {
            c.set_inline_editor(Some(editor.root.upcast_ref()));
        } else {
            clear(&self.floating_editor_slot);
            self.floating_editor_slot.append(&editor.root);
            self.floating_editor_slot.set_visible(true);
        }
        self.editing.replace(Some(editor.clone()));
        editor.focus_initial();
        true
    }

    pub fn start_edit_selected_tag(&self) -> bool {
        if self.modes.is_type_mode() || self.modes.is_preview_readonly() {
            return false;
        }
        let selected = self.tag_ctrl.selection.borrow().items().to_vec();
        let [tag] = selected.as_slice() else {
            return false;
        };
        let in_attached =
            self.attached_chips.borrow().iter().any(|e| &e.tag == tag);
        let origin = if in_attached {
            Origin::Inspector
        } else {
            Origin::Library
        };
        self.start_inline_edit(tag, origin)
    }

    fn show_lists(&self) {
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

    fn sync_attached_layout(&self) {
        self.attached_collapse.sync();
        let collapse = self.attached_collapse.clone();
        glib::idle_add_local_once(move || collapse.sync());
    }

    fn sync_attached(&self, targets: usize, tags: &[(TypedTag, usize)]) {
        self.selected_tag_overlay.set_visible(targets > 0);
        self.selected_tag_box.set_visible(targets > 0);
        if targets == 0 {
            self.attached_collapse.expanded.set(false);
        }
        let filter = self.finder.filter();
        if self.modes.is_type_mode() {
            let (filtered, total) = if targets == 0 {
                (Vec::new(), 0)
            } else {
                let total =
                    attached_types_for_filter(tags, &TagFilter::default())
                        .len();
                (attached_types_for_filter(tags, &filter), total)
            };
            let heading = selected_types_heading(
                targets,
                filtered.len(),
                total,
                !filter.is_empty(),
            );
            self.selected_tag_section.set_label(Some(&heading));
            if !replaced(
                &self.shown_attached,
                ShownAttached::Types(targets, filtered.clone()),
            ) {
                self.type_ctrl.sync_styles();
                self.attached_collapse.sync();
                return;
            }
            self.attached_collapse.expanded.set(false);
            self.cancel_inline_edit();
            self.attached.remove_all();
            self.attached_chips.borrow_mut().clear();
            self.attached_type_chips.borrow_mut().clear();
            for entry in &filtered {
                let chip = self.type_chip(&self.attached, entry);
                self.attached_type_chips.borrow_mut().push(chip);
            }
            self.attached_keys.borrow_mut().clear();
            let next_keys: Vec<TagType> =
                filtered.iter().map(|e| e.tag_type.clone()).collect();
            if *self.attached_type_keys.borrow() != next_keys {
                *self.attached_type_keys.borrow_mut() = next_keys;
                self.tags.invalidate();
                self.system.invalidate();
            }
            self.rebuild_type_chips();
            self.type_ctrl.retain_visible();
            self.sync_attached_layout();
            return;
        }

        let mut filtered: Vec<(TypedTag, usize)> = if targets == 0 {
            Vec::new()
        } else {
            tags.iter()
                .filter(|(tag, _)| filter.admits(tag))
                .cloned()
                .collect()
        };
        sort_attached_tags_for_filter(&mut filtered, &filter);
        let heading = selected_tags_heading(
            targets,
            filtered.len(),
            tags.len(),
            !filter.is_empty(),
        );
        self.selected_tag_section.set_label(Some(&heading));
        if !replaced(
            &self.shown_attached,
            ShownAttached::Tags(targets, filtered.clone()),
        ) {
            self.tag_ctrl.sync_styles();
            self.attached_collapse.sync();
            return;
        }
        self.attached_collapse.expanded.set(false);
        self.cancel_inline_edit();
        self.attached.remove_all();
        self.attached_chips.borrow_mut().clear();
        self.attached_type_chips.borrow_mut().clear();
        for (tag, count) in &filtered {
            self.attached_chip(tag, *count, targets);
        }
        self.attached_type_keys.borrow_mut().clear();
        let next_keys: Vec<TypedTag> =
            filtered.iter().map(|(tag, _)| tag.clone()).collect();
        if *self.attached_keys.borrow() != next_keys {
            *self.attached_keys.borrow_mut() = next_keys;
            self.tags.invalidate();
            self.system.invalidate();
        }
        self.rebuild_tag_chips();
        self.tag_ctrl.retain_visible();
        self.sync_tag_compaction();
        self.sync_attached_layout();
    }

    fn refresh_inspector_view(&self) {
        let (targets, tags) = self.last_inspector.borrow().clone();
        let epoch = self.epoch.get();
        self.finder.sync();
        self.sync_filter_frames();
        self.show_create_buttons(&tags, targets, epoch);
        self.sync_attached(targets, &tags);
        self.show_lists();
        self.tag_ctrl.sync_styles();
        self.type_ctrl.sync_styles();
    }

    pub fn show_inspector(
        &self,
        targets: usize,
        tags: Vec<(TypedTag, usize)>,
        epoch: u64,
    ) {
        self.last_inspector.replace((targets, tags));
        self.epoch.set(epoch);
        self.refresh_inspector_view();
    }

    pub fn show_stage(&self, shelf: &StageShelf, trash_mode: bool) {
        set_class(&self.trash, "trash-active", trash_mode);
        self.stage_pane.show(shelf);
    }

    pub fn apply_finder_filter(&self, query: &str) {
        self.finder.set_filter(query);
        self.refresh_inspector_view();
    }

    pub fn add_cut_types(&self, types: Vec<TagType>) -> Option<u64> {
        if types.is_empty() {
            return None;
        }
        let id = self.next_cut_id.get().wrapping_add(1);
        self.next_cut_id.set(id);
        self.cut_types.borrow_mut().push(CutEntry {
            id,
            kind: CutKind::Types(types),
        });
        self.rebuild_cut_type_chips();
        Some(id)
    }

    pub fn add_cut_operand(&self, operand: String) -> Option<u64> {
        if operand.trim().is_empty() {
            return None;
        }
        let id = self.next_cut_id.get().wrapping_add(1);
        self.next_cut_id.set(id);
        self.cut_types.borrow_mut().push(CutEntry {
            id,
            kind: CutKind::Operand(operand),
        });
        self.rebuild_cut_type_chips();
        Some(id)
    }

    pub fn remove_cut_type(&self, id: u64) -> bool {
        let mut list = self.cut_types.borrow_mut();
        let before = list.len();
        list.retain(|entry| entry.id != id);
        let removed = list.len() != before;
        drop(list);
        if removed {
            self.rebuild_cut_type_chips();
        }
        removed
    }

    fn rebuild_cut_type_chips(&self) {
        self.cut_types_flow.remove_all();
        let entries = self.cut_types.borrow().clone();
        self.cut_type_box.set_visible(!entries.is_empty());
        for entry in &entries {
            let chip = build_cut_chip(entry, &self.ctx, &self.modes);
            self.cut_types_flow.append(&chip);
        }
    }

    #[cfg(test)]
    pub(crate) fn show_types_tab(&self) {
        self.modes.type_toggle().set_active(true);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn show_tags_tab(&self) {
        self.modes.type_toggle().set_active(false);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn simulate_tag_click(&self, tag: &TypedTag, ctrl: bool) {
        self.simulate_tag_click_mods(
            tag,
            ClickMods {
                ctrl,
                ..Default::default()
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn simulate_tag_click_mods(
        &self,
        tag: &TypedTag,
        mods: ClickMods,
    ) {
        self.tag_ctrl.handle_chip_click(tag.clone(), mods);
    }

    #[cfg(test)]
    pub(crate) fn simulate_type_click_mods(
        &self,
        tag_type: &TagType,
        mods: ClickMods,
    ) {
        self.type_ctrl.handle_chip_click(tag_type.clone(), mods);
    }

    #[cfg(test)]
    pub(crate) fn set_modifier_keys_for_test(&self, ctrl: bool, alt: bool) {
        self.modes.set_modifiers(ctrl, alt);
    }

    #[cfg(test)]
    pub(crate) fn open_click_mode_menu_for_test(&self) {
        self.modes.open_click_mode_menu();
    }

    #[cfg(test)]
    pub(crate) fn open_func_mode_menu_for_test(&self) {
        self.modes.open_func_mode_menu();
    }

    #[cfg(test)]
    pub(crate) fn visible_tag_order_for_test(&self) -> Vec<TypedTag> {
        self.tag_ctrl.ordered_keys()
    }

    #[cfg(test)]
    pub(crate) fn random_seed_for_test(&self) -> Option<u64> {
        self.modes.random_seed()
    }

    #[cfg(test)]
    pub(crate) fn visible_attached_tag_order_for_test(&self) -> Vec<TypedTag> {
        self.attached_chips
            .borrow()
            .iter()
            .map(|entry| entry.tag.clone())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn visible_library_tag_order_for_test(&self) -> Vec<TypedTag> {
        self.tags
            .chips
            .borrow()
            .iter()
            .chain(self.system.chips.borrow().iter())
            .map(|entry| entry.tag.clone())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn simulate_rubberband_select(&self, tags: &[TypedTag]) {
        self.simulate_tag_drag(&[], tags);
    }

    #[cfg(test)]
    pub(crate) fn simulate_rubberband_add(&self, tags: &[TypedTag]) {
        let base = self.tag_ctrl.selection.borrow().items().to_vec();
        self.simulate_tag_drag(&base, tags);
    }

    #[cfg(test)]
    fn simulate_tag_drag(&self, base: &[TypedTag], tags: &[TypedTag]) {
        if self.tab() != SideTab::Tags {
            return;
        }
        self.tag_ctrl
            .selection
            .borrow_mut()
            .set_from_drag(base, tags);
        self.tag_ctrl.sync_styles();
        self.tag_ctrl.commit_selection();
    }

    #[cfg(test)]
    pub(crate) fn simulate_type_rubberband_select(&self, types: &[TagType]) {
        self.type_ctrl
            .selection
            .borrow_mut()
            .set_from_drag(&[], types);
        self.type_ctrl.sync_styles();
        self.type_ctrl.commit_selection();
    }

    #[cfg(test)]
    pub(crate) fn backspace_finder_kind_ghost_for_test(&self) -> bool {
        self.finder.input.clear_ghost_if_empty()
    }
}
