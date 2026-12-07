use relm4::gtk;
use relm4::gtk::prelude::*;

use super::super::{button, resource_icon_image, Tx};
use crate::app::Msg;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteBannerIcon {
    Items,
    Tags,
    Types,
}

impl DeleteBannerIcon {
    pub(super) fn widget_name(self) -> &'static str {
        match self {
            Self::Items => "delete-preview-icon-items",
            Self::Tags => "delete-preview-icon-tags",
            Self::Types => "delete-preview-icon-types",
        }
    }
}

fn build_preview_target_icon() -> gtk::Box {
    let container = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    container.set_widget_name("delete-preview-icon");
    container.add_css_class("delete-preview-icon");

    let items_icon = gtk::Image::from_icon_name("folder-documents-symbolic");
    items_icon.set_widget_name("delete-preview-icon-items");
    items_icon.set_pixel_size(20);
    container.append(&items_icon);

    let tags_icon = resource_icon_image(
        "typedtag-symbolic.svg",
        "delete-preview-icon-tags",
        24,
    );
    tags_icon.set_visible(false);
    container.append(&tags_icon);

    let types_icon = resource_icon_image(
        "typedtag-type-symbolic.svg",
        "delete-preview-icon-types",
        24,
    );
    types_icon.set_visible(false);
    container.append(&types_icon);
    container
}
pub(super) fn configure_confirm_label(btn: &gtk::Button) {
    if let Some(label) = btn.child().and_downcast::<gtk::Label>() {
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_xalign(0.0);
    }
}

pub(super) fn build_preview_bar(
    tx: &Tx,
) -> (gtk::Box, gtk::Box, gtk::Button, gtk::Label) {
    let bar = gtk::Box::new(gtk::Orientation::Vertical, 6);
    bar.set_widget_name("delete-preview-bar");
    bar.add_css_class("delete-preview-bar");
    bar.set_margin_start(6);
    bar.set_margin_end(8);
    bar.set_visible(false);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    header.set_widget_name("delete-preview-header");
    let icon = build_preview_target_icon();
    icon.set_valign(gtk::Align::Center);
    let confirm = button("", tx, Msg::ConfirmDeletePreview);
    confirm.set_widget_name("delete-preview-confirm");
    confirm.add_css_class("destructive-action");
    confirm.set_hexpand(true);
    confirm.set_halign(gtk::Align::Start);
    configure_confirm_label(&confirm);
    let cancel = button("キャンセル", tx, Msg::CancelDeletePreview);
    cancel.set_widget_name("delete-preview-cancel");
    cancel.set_valign(gtk::Align::Center);
    header.append(&icon);
    header.append(&confirm);
    header.append(&cancel);

    let detail = gtk::Label::new(None);
    detail.set_widget_name("delete-preview-detail");
    detail.set_hexpand(true);
    detail.set_halign(gtk::Align::Fill);
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    detail.set_ellipsize(gtk::pango::EllipsizeMode::None);

    bar.append(&header);
    bar.append(&detail);
    (bar, icon, confirm, detail)
}
