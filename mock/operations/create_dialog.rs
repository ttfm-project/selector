use relm4::gtk;
use relm4::gtk::prelude::*;

use super::new_item::{
    filter_create_type_candidates, parse_tag_or_type_input, CreateChoice,
    CreationBranch, ParsedTagOrType, TagOrTypeMode,
};
use crate::focus::open_apps::template_icon;
use crate::kit::icons::resolve_gicon_image;
use crate::kit::{clear, resource_icon_image, scrolled};

pub(crate) fn creation_destination_text(branch: &CreationBranch) -> String {
    match &branch.parentdir {
        Some(dir) => format!("作成先: {}", dir.display()),
        None => "作成先: TTFM Itemfile / アイテム".to_string(),
    }
}

pub(crate) fn format_inherited_tags(tags: &[ttfm::TypedTag]) -> Option<String> {
    if tags.is_empty() {
        return None;
    }
    let joined = tags
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("付与されるタグ: {joined}"))
}

pub(crate) fn creation_tags_text(branch: &CreationBranch) -> Option<String> {
    format_inherited_tags(&branch.tags)
}

pub(crate) fn create_choice_icon(choice: &CreateChoice) -> gtk::Image {
    match choice {
        CreateChoice::Item => {
            let img = gtk::Image::from_icon_name("ttfm-item-symbolic");
            img.set_pixel_size(16);
            img
        }
        CreateChoice::TextFile => {
            let img = gtk::Image::from_icon_name("text-x-generic-symbolic");
            img.set_pixel_size(16);
            img
        }
        CreateChoice::TagOrType => resource_icon_image(
            "typedtag-symbolic.svg",
            "create-tag-type-icon",
            16,
        ),
        CreateChoice::Template(tpl) => resolve_gicon_image(
            template_icon(&tpl.path).as_ref(),
            "text-x-generic-symbolic",
            16,
        ),
    }
}

pub(crate) fn build_create_menu_widget(
    header_text: &str,
    items: &[super::new_item::CreationMenuItem],
    disabled_notice: Option<&str>,
    tx: &relm4::Sender<crate::app::Msg>,
    panel: &crate::kit::overlay::Panel,
) -> gtk::ScrolledWindow {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.set_margin_top(4);
    list.set_margin_bottom(4);
    list.set_margin_start(4);
    list.set_margin_end(4);
    let header = gtk::Label::new(Some(header_text));
    header.set_widget_name("create-menu-header");
    header.add_css_class("focus-open-apps-header");
    header.set_halign(gtk::Align::Start);
    header.set_xalign(0.0);
    header.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    header.set_max_width_chars(36);
    header.set_margin_start(6);
    header.set_margin_end(6);
    list.append(&header);
    list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    if items.is_empty() {
        if let Some(reason) = disabled_notice {
            let lbl = gtk::Label::new(Some("(ファイル作成不可)"));
            lbl.set_widget_name("create-menu-disabled");
            lbl.add_css_class("dim-label");
            lbl.set_halign(gtk::Align::Start);
            lbl.set_margin_start(8);
            lbl.set_margin_end(8);
            lbl.set_margin_top(4);
            lbl.set_margin_bottom(4);
            lbl.set_tooltip_text(Some(reason));
            list.append(&lbl);
        }
    }
    let mut inserted_sep = false;
    for entry in items {
        if entry.is_template && !inserted_sep {
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            inserted_sep = true;
        }
        let btn = gtk::Button::new();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let icon = create_choice_icon(&entry.choice);
        let lbl = gtk::Label::new(Some(&entry.label));
        lbl.set_halign(gtk::Align::Start);
        lbl.set_xalign(0.0);
        row.append(&icon);
        row.append(&lbl);
        btn.set_child(Some(&row));
        btn.add_css_class("flat");
        let (tx, panel, choice) =
            (tx.clone(), panel.clone(), entry.choice.clone());
        btn.connect_clicked(move |_| {
            panel.close();
            tx.emit(crate::app::Msg::CreateNewItem(choice.clone()));
        });
        list.append(&btn);
    }
    let scroller = scrolled(&list, false);
    scroller.set_propagate_natural_height(true);
    scroller.set_max_content_height(320);
    scroller.set_propagate_natural_width(true);
    scroller.set_max_content_width(420);
    scroller
}

pub(crate) fn build_create_menu_notice(
    header_text: &str,
    reason: &str,
) -> gtk::ScrolledWindow {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.set_margin_top(4);
    list.set_margin_bottom(4);
    list.set_margin_start(4);
    list.set_margin_end(4);
    let header = gtk::Label::new(Some(header_text));
    header.set_widget_name("create-menu-header");
    header.add_css_class("focus-open-apps-header");
    header.set_halign(gtk::Align::Start);
    header.set_xalign(0.0);
    header.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    header.set_max_width_chars(36);
    header.set_margin_start(6);
    header.set_margin_end(6);
    list.append(&header);
    list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let lbl = gtk::Label::new(Some(reason));
    lbl.set_widget_name("create-menu-disabled");
    lbl.add_css_class("dim-label");
    lbl.set_halign(gtk::Align::Start);
    lbl.set_xalign(0.0);
    lbl.set_wrap(true);
    lbl.set_max_width_chars(36);
    lbl.set_margin_start(8);
    lbl.set_margin_end(8);
    lbl.set_margin_top(4);
    lbl.set_margin_bottom(4);
    lbl.set_tooltip_text(Some(reason));
    list.append(&lbl);
    let scroller = scrolled(&list, false);
    scroller.set_propagate_natural_height(true);
    scroller.set_max_content_height(320);
    scroller.set_propagate_natural_width(true);
    scroller.set_max_content_width(420);
    scroller
}

pub(crate) fn tag_or_type_status_text(
    db: &crate::domain::db::Db,
    raw: &str,
    mode: TagOrTypeMode,
) -> String {
    match parse_tag_or_type_input(raw, mode) {
        Ok(ParsedTagOrType::Type(ty)) if db.knows_type(&ty) => {
            "既存の Type です（:Label を続けるとタグ定義を作成します）".into()
        }
        Ok(ParsedTagOrType::Type(ty)) => format!("Type 定義を作成: {ty}"),
        Ok(ParsedTagOrType::Tag(tag)) if db.is_defined(&tag) => {
            format!("既存のタグ定義です: {tag}")
        }
        Ok(ParsedTagOrType::Tag(tag)) => format!("タグ定義を作成: {tag}"),
        Err(msg) => msg.to_string(),
    }
}

pub(crate) fn fill_type_candidate_buttons(
    cand_list: &gtk::Box,
    cand_scroll: &gtk::ScrolledWindow,
    entry: &gtk::Entry,
    all_types: &[String],
) {
    clear(cand_list);
    let matches = filter_create_type_candidates(all_types, &entry.text());
    cand_scroll.set_visible(!matches.is_empty());
    for ty in matches {
        let btn = gtk::Button::with_label(&format!("{ty}:"));
        btn.add_css_class("flat");
        if let Some(lbl) = btn.child().and_downcast::<gtk::Label>() {
            lbl.set_halign(gtk::Align::Start);
            lbl.set_xalign(0.0);
        }
        let target = entry.downgrade();
        btn.connect_clicked(move |_| {
            if let Some(target) = target.upgrade() {
                target.set_text(&format!("{ty}:"));
                target.grab_focus();
                target.set_position(-1);
            }
        });
        cand_list.append(&btn);
    }
}
