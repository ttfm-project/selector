use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use super::decal::{
    build_decal_modal_form, build_decal_modal_form_inner, DecalDialogForm,
};
use super::DecalSide;
use crate::kit::overlay::Modal;
use crate::operations::decal::DecalEntry;
use crate::operations::dir_drop::DirDropAnalysis;
use crate::operations::path_card::{
    build_path_card_form, build_path_card_preview, PathCardForm, PathCardPlan,
    PathCardRequest,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirDropChoice {
    Path(PathCardPlan),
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
    path_form: PathCardForm,
    decal_form: Option<DecalDialogForm>,
}

impl DirDropModalForm {
    pub fn resolve_choice(&self) -> Result<Option<DirDropChoice>, String> {
        match self.active_page.get() {
            DirDropPage::Choose => Ok(None),
            DirDropPage::File => {
                Ok(self.path_form.resolve_plan().map(DirDropChoice::Path))
            }
            DirDropPage::Decal => {
                let Some(form) = &self.decal_form else {
                    return Err("複写可能なタグがありません".into());
                };
                Ok(Some(DirDropChoice::Decal(form.effective_query()?)))
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn path_form(&self) -> &PathCardForm {
        &self.path_form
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

/// Build two independent floating preview cards (Left: Decal, Right: File
/// Move/Copy Path Card) directly on the dimmed backdrop, switching into full
/// editable pages with a top-left Back button.
pub fn build_dir_drop_modal_form(
    make_sides: impl Fn() -> (DecalSide, DecalSide),
    analysis: &DirDropAnalysis,
    decal_entries: &[DecalEntry],
    path_req: PathCardRequest,
    path_icons: (Option<gtk::Widget>, Option<gtk::Widget>),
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

    let choose_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    choose_page.set_halign(gtk::Align::Center);
    choose_page.set_valign(gtk::Align::Center);

    let choices_row = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    choices_row.set_homogeneous(true);
    choices_row.set_halign(gtk::Align::Center);
    choices_row.set_valign(gtk::Align::Center);

    let decal_inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let decal_in_title = gtk::Label::new(Some("タグの複写"));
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
        decal_inner.append(&build_passive_actions_row("複写"));
        None
    } else {
        let empty = gtk::Label::new(Some("複写可能なタグがありません"));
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
        "タグの複写",
        "dir-drop-choose-decal",
        &decal_inner,
    );
    if let Some(hint) = empty_decal_hint {
        left_col.add_css_class("dir-drop-choice-disabled");
        decal_card.add_css_class("dir-drop-card-disabled");
        decal_card.set_tooltip_text(Some("複写可能なタグがありません"));
        let hint_cb = hint.downgrade();
        decal_card.connect_clicked(move |_| {
            if let Some(hint) = hint_cb.upgrade() {
                hint.set_text("複写可能なタグがありません");
            }
        });
    }

    let file_inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let file_in_title = gtk::Label::new(Some("ファイルを移動 / コピー"));
    file_in_title.add_css_class("decal-title");
    file_in_title.set_halign(gtk::Align::Center);
    file_inner.append(&file_in_title);
    let (pf_from, pf_to) = make_sides();
    let pf_body = build_path_card_preview(
        &pf_from,
        &pf_to,
        &analysis.dest_dir,
        analysis.can_move(),
        analysis.skipped_non_file_count,
    );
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

    let path_form =
        build_path_card_form(path_req, path_icons.0, path_icons.1, modal);
    stack.add_named(&path_form.root, Some("file"));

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
            build_dir_drop_header("dir-drop-decal-back-btn", "タグの複写");
        let (actions, confirm_btn) =
            build_dir_actions_row("dir-drop-decal-confirm-btn", "複写", modal);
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

    if let Some(file_back) = path_form.back_btn() {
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
    }

    let (st_fo, page_fo, modal_fo, btn_fo, init_w) = (
        stack.downgrade(),
        active_page.clone(),
        modal.downgrade(),
        path_form.confirm_btn().downgrade(),
        path_form.initial_width(),
    );
    file_card.connect_clicked(move |_| {
        page_fo.set(DirDropPage::File);
        modal_fo.set_bare_card(false);
        modal_fo.set_card_width(init_w);
        let btn = btn_fo.upgrade();
        modal_fo.set_primary_button(btn.clone());
        if let Some(st) = st_fo.upgrade() {
            st.set_visible_child_name("file");
        }
        if let Some(b) = btn {
            if b.is_sensitive() {
                b.grab_focus();
            }
        }
    });

    stack.set_visible_child_name("choose");
    root.append(&stack);

    DirDropModalForm {
        root,
        active_page,
        path_form,
        decal_form,
    }
}
