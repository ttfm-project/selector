use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::finder::{
    clear_window_focus, finder_has_focus, should_clear_finder_focus, Finder,
};
use super::library::{build_trash_button, AddButton};
use super::listing::{
    chip_wrap, sync_wrap_compaction, wire_wrap_compaction,
    AttachedCollapseState, Listing,
};
use super::modes::{ModeControllerInit, SideModeController};
use super::rubberband::{attach_rubberband, SideRubberband};
use super::selection::{
    ChipEntry, TagSelectionController, TypeChipEntry, TypeSelectionController,
};
use super::tag_editor::TagInlineEditor;
use super::{load_at_bottom, page, Side, SideAddKind, TagList};
use crate::app::Msg;
use crate::domain::selection::{TagSelection, TypeSelection};
use crate::domain::{QueryCompleter, TagCatalog};
use crate::kit::dnd::{self, Zone};
use crate::kit::UiShell;
use crate::query_bar::QueryChipStates;

impl Side {
    pub fn new(
        shell: &UiShell,
        catalog: Rc<dyn TagCatalog>,
        completer: Rc<dyn QueryCompleter>,
    ) -> Self {
        let tx = &shell.tx;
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

        let tags = Listing::new(shell, TagList::User);
        let grouped_frames = gtk::Box::new(gtk::Orientation::Vertical, 6);
        grouped_frames.set_widget_name("side-grouped-frames");
        let grouped_types_flow = chip_wrap();
        grouped_types_flow.set_widget_name("side-grouped-types");
        let grouped_more =
            crate::kit::button("さらに表示", tx, Msg::MoreTags(TagList::User));
        grouped_more.set_halign(gtk::Align::Start);
        grouped_more.set_visible(false);
        let grouped_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
        grouped_box.set_widget_name("side-grouped-box");
        grouped_box.append(&grouped_frames);
        grouped_box.append(&grouped_types_flow);
        grouped_box.append(&grouped_more);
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
            shell: shell.clone(),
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
            shell: shell.clone(),
            selection: tag_sel,
            anchor: Rc::default(),
            last_emitted: tag_last_emitted,
            chips: tag_chips,
            query_chips: query_chips.clone(),
            finder: finder.clone(),
            modes: modes.clone(),
        });
        let type_ctrl = Rc::new(TypeSelectionController {
            shell: shell.clone(),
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
        filter_box.append(&grouped_box);
        filter_box.append(&tags.flow);
        filter_box.append(&tags.more);

        let tags_scroll =
            page(&[cut_type_box.upcast_ref(), filter_box.upcast_ref()]);
        load_at_bottom(&tags_scroll, shell, TagList::Bottom);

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
            shell.panel.clone(),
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

        Self {
            inspector,
            shell: shell.clone(),
            catalog,
            completer,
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
            attached_tick_pending: Rc::new(Cell::new(false)),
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
            grouped_box,
            grouped_frames,
            grouped_types_flow,
            grouped_more,
            grouped_types: RefCell::default(),
            grouped_type_cursor: Cell::new(None),
            grouped_started: Cell::new(false),
            grouped_loaded_for: RefCell::new(None),
            grouped_default_top: RefCell::default(),
            grouped_tag_chips: Rc::default(),
            manual_expanded_types: Rc::default(),
            manual_collapsed_types: Rc::default(),
            tags,
            shown_attached: RefCell::default(),
            last_inspector: RefCell::default(),
            epoch: Cell::new(0),
            tags_scroll,
            tags_width,
            query_chips,
            tag_ctrl,
            type_ctrl,
        }
    }
}
