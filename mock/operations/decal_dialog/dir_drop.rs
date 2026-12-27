use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;

use super::decal::{
    build_decal_modal_form, build_decal_modal_form_inner, DecalDialogForm,
};
use super::{build_direction_cards, DecalSide};
use crate::kit::overlay::Modal;
use crate::operations::decal::DecalEntry;
use crate::operations::dir_drop::DirDropAnalysis;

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
    let hint_cb = hint_lbl.downgrade();
    click.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(hint_cb) = hint_cb.upgrade() {
            hint_cb.set_text(msg);
        }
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
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.add_css_class("dir-drop-choice-col");
    col.set_halign(gtk::Align::Fill);
    col.set_valign(gtk::Align::Fill);

    let heading = gtk::Label::new(Some(outer_title));
    heading.add_css_class("dir-drop-outer-title");
    heading.set_halign(gtk::Align::Fill);
    heading.set_xalign(0.5);
    col.append(&heading);

    let btn = gtk::Button::new();
    btn.set_widget_name(btn_name);
    btn.add_css_class("dir-drop-standalone-card");
    btn.add_css_class("dir-drop-preview-card");
    btn.set_size_request(308, -1);
    btn.set_vexpand(true);
    btn.set_valign(gtk::Align::Fill);

    let heading_click = gtk::GestureClick::new();
    heading_click.set_button(gdk::BUTTON_PRIMARY);
    let btn_weak = btn.downgrade();
    heading_click.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(btn) = btn_weak.upgrade() {
            btn.emit_clicked();
        }
    });
    heading.add_controller(heading_click);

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
    let modal_cancel = modal.downgrade();
    cancel_btn.connect_clicked(move |_| modal_cancel.cancel());
    actions.append(&cancel_btn);

    let confirm_btn = gtk::Button::with_label(confirm_label);
    confirm_btn.set_widget_name(confirm_name);
    confirm_btn.add_css_class("modal-confirm-btn");
    let modal_ok = modal.downgrade();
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
            inherit_check.downgrade(),
            confirm_btn.downgrade(),
            hint_lbl.downgrade(),
        );
        move |is_copy: bool| {
            copy_mode.set(is_copy);
            if let Some(inherit_check) = inherit_check.upgrade() {
                inherit_check.set_sensitive(is_copy);
                inherit_check.set_opacity(if is_copy { 1.0 } else { 0.35 });
            }
            if let Some(confirm_btn) = confirm_btn.upgrade() {
                confirm_btn.set_label(if is_copy {
                    "コピー"
                } else {
                    "移動"
                });
                confirm_btn.set_sensitive(if is_copy {
                    can_copy
                } else {
                    can_move
                });
            }
            if let Some(hint_lbl) = hint_lbl.upgrade() {
                hint_lbl.set_text("");
            }
        }
    };
    sync_file_ui(initial_copy);

    let (sync_move, copy_restore, hint_move) = (
        sync_file_ui.clone(),
        copy_btn.downgrade(),
        hint_lbl.downgrade(),
    );
    move_btn.connect_toggled(move |b| {
        if !b.is_active() {
            return;
        }
        if !can_move {
            if let Some(copy_restore) = copy_restore.upgrade() {
                copy_restore.set_active(true);
            }
            if let Some(hint_move) = hint_move.upgrade() {
                hint_move.set_text("すでにこのフォルダ内にあります");
            }
            return;
        }
        sync_move(false);
    });
    let (move_restore, hint_copy) =
        (move_btn.downgrade(), hint_lbl.downgrade());
    copy_btn.connect_toggled(move |b| {
        if !b.is_active() {
            return;
        }
        if !can_copy {
            if let Some(move_restore) = move_restore.upgrade() {
                move_restore.set_active(true);
            }
            if let Some(hint_copy) = hint_copy.upgrade() {
                hint_copy.set_text("このアイテムはコピーできません");
            }
            return;
        }
        sync_file_ui(true);
    });
    let (inherit_ref, hint_inh) = (inherit_tags.clone(), hint_lbl.downgrade());
    inherit_check.connect_toggled(move |c| {
        inherit_ref.set(c.is_active());
        if let Some(hint_inh) = hint_inh.upgrade() {
            hint_inh.set_text("");
        }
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
        left_col.add_css_class("dir-drop-choice-disabled");
        decal_card.add_css_class("dir-drop-card-disabled");
        decal_card.set_tooltip_text(Some("コピー可能なタグがありません"));
        let hint_cb = hint.downgrade();
        decal_card.connect_clicked(move |_| {
            if let Some(hint) = hint_cb.upgrade() {
                hint.set_text("コピー可能なタグがありません");
            }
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
            (stack.downgrade(), active_page.clone(), modal.downgrade());
        back_btn.connect_clicked(move |_| {
            page_back.set(DirDropPage::Choose);
            modal_back.set_primary_button(None);
            modal_back.set_bare_card(true);
            if let Some(st) = st_back.upgrade() {
                st.set_visible_child_name("choose");
            }
        });

        let (st_open, page_open, modal_open, btn_open, valid_open) = (
            stack.downgrade(),
            active_page.clone(),
            modal.downgrade(),
            confirm_btn.downgrade(),
            form.valid.clone(),
        );
        decal_card.connect_clicked(move |_| {
            page_open.set(DirDropPage::Decal);
            modal_open.set_bare_card(false);
            modal_open.set_primary_button(btn_open.upgrade());
            modal_open.set_primary_sensitive(valid_open.get());
            if let Some(st) = st_open.upgrade() {
                st.set_visible_child_name("decal");
            }
        });
        Some(form)
    } else {
        None
    };

    let (st_fb, page_fb, modal_fb) =
        (stack.downgrade(), active_page.clone(), modal.downgrade());
    file_back.connect_clicked(move |_| {
        page_fb.set(DirDropPage::Choose);
        modal_fb.set_primary_button(None);
        modal_fb.set_bare_card(true);
        if let Some(st) = st_fb.upgrade() {
            st.set_visible_child_name("choose");
        }
    });

    let (st_fo, page_fo, modal_fo, btn_fo) = (
        stack.downgrade(),
        active_page.clone(),
        modal.downgrade(),
        file_confirm.downgrade(),
    );
    file_card.connect_clicked(move |_| {
        page_fo.set(DirDropPage::File);
        modal_fo.set_bare_card(false);
        let btn = btn_fo.upgrade();
        modal_fo.set_primary_button(btn.clone());
        if let Some(st) = st_fo.upgrade() {
            st.set_visible_child_name("file");
        }
        if let Some(b) = btn {
            b.grab_focus();
        }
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
