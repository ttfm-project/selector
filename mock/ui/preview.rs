mod image;
#[cfg(test)]
mod tests;
mod text;

use std::cell::Cell;
use std::rc::Rc;

use image::build_image_medium;
#[cfg(test)]
use image::canvas_cursor_name;
pub use image::PreparedImageViewer;
use relm4::gtk;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;
use text::{build_text_preview, TextPreviewSpec};
pub use text::{ActiveTextEditor, TextEditInit};
use ttfm::types::ItemId;

use super::Tx;
use crate::app::Msg;
#[cfg(test)]
use crate::model::preview::ImageZoom;
use crate::model::preview::{
    DirEntryPreview, FocusNav, FocusPreviewMode, PreviewContent, PreviewKind,
};

pub struct BuiltPreview {
    pub body: gtk::Widget,
    pub toolbar: Option<gtk::Box>,
    pub editor: Option<ActiveTextEditor>,
}

pub fn build_mode_switcher(
    kind: PreviewKind,
    active: FocusPreviewMode,
    tx: &Tx,
) -> gtk::Box {
    let box_row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    box_row.set_widget_name("focus-preview-modes");
    box_row.add_css_class("focus-preview-modes");
    let target = active.toggled();
    let icon = match target {
        FocusPreviewMode::Large => "view-fullscreen-symbolic",
        FocusPreviewMode::Medium => "view-restore-symbolic",
    };
    let btn = gtk::Button::from_icon_name(icon);
    btn.set_widget_name(target.widget_name());
    btn.set_tooltip_text(Some(target.tooltip()));
    let tx = tx.clone();
    btn.connect_clicked(move |_| {
        tx.emit(Msg::SetFocusPreviewMode(kind, target));
    });
    box_row.append(&btn);
    box_row
}

pub fn build_close_button(tx: &Tx) -> gtk::Button {
    let btn = gtk::Button::from_icon_name("window-close-symbolic");
    btn.set_widget_name("focus-close-btn");
    btn.add_css_class("focus-close-btn");
    btn.set_tooltip_text(Some("閉じる (Esc)"));
    let tx = tx.clone();
    btn.connect_clicked(move |_| tx.emit(Msg::ClickBackground));
    btn
}

pub fn build_nav_pos_label(nav: FocusNav) -> gtk::Label {
    let pos = gtk::Label::new(Some(&nav.format_pos()));
    pos.set_widget_name("focus-nav-pos");
    pos.add_css_class("dim-label");
    pos
}

fn build_directory_preview(
    entries: &[DirEntryPreview],
    truncated: bool,
    mode: FocusPreviewMode,
) -> BuiltPreview {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    list.set_widget_name("focus-preview-dir");
    list.add_css_class("focus-preview-dir");
    if entries.is_empty() {
        let empty = gtk::Label::new(Some("空のディレクトリ"));
        empty.add_css_class("dim-label");
        empty.set_halign(gtk::Align::Start);
        list.append(&empty);
    } else {
        for entry in entries {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let icon_name = if entry.is_dir {
                "folder-symbolic"
            } else {
                "text-x-generic-symbolic"
            };
            let icon = gtk::Image::from_icon_name(icon_name);
            icon.set_pixel_size(16);
            let label = gtk::Label::new(Some(&entry.name));
            label.set_halign(gtk::Align::Start);
            label.set_ellipsize(pango::EllipsizeMode::Middle);
            row.append(&icon);
            row.append(&label);
            list.append(&row);
        }
        if truncated {
            let more = gtk::Label::new(Some("… さらに項目があります"));
            more.add_css_class("dim-label");
            more.set_halign(gtk::Align::Start);
            list.append(&more);
        }
    }

    let scroller = super::scrolled(&list, false);
    scroller.add_css_class("focus-preview-frame");
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    if mode == FocusPreviewMode::Medium {
        scroller.set_size_request(520, -1);
    }
    BuiltPreview {
        body: scroller.upcast(),
        toolbar: None,
        editor: None,
    }
}

pub fn build_text_editor_preview(
    source_path: Option<&std::path::Path>,
    mode: FocusPreviewMode,
    text_font_size: &Rc<Cell<u16>>,
    tx: &Tx,
    edit: TextEditInit,
) -> BuiltPreview {
    let text_len = edit.base_text.len();
    build_text_preview(TextPreviewSpec {
        text: "",
        source_path,
        loaded_bytes: text_len,
        total_bytes: text_len,
        truncated: false,
        mode,
        font_size: text_font_size,
        tx,
        edit: Some(edit),
    })
}

pub fn build_preview_body(
    content: &PreviewContent,
    mode: FocusPreviewMode,
    image_drag: Option<(ItemId, String)>,
    text_font_size: &Rc<Cell<u16>>,
    tx: &Tx,
) -> Option<BuiltPreview> {
    match content {
        PreviewContent::Image { path } if mode == FocusPreviewMode::Medium => {
            build_image_medium(path, image_drag)
        }
        PreviewContent::Image { .. } => None,
        PreviewContent::Text {
            text,
            source_path,
            loaded_bytes,
            total_bytes,
            truncated,
        } => Some(build_text_preview(TextPreviewSpec {
            text,
            source_path: source_path.as_deref(),
            loaded_bytes: *loaded_bytes,
            total_bytes: *total_bytes,
            truncated: *truncated,
            mode,
            font_size: text_font_size,
            tx,
            edit: None,
        })),
        PreviewContent::Directory { entries, truncated } => {
            Some(build_directory_preview(entries, *truncated, mode))
        }
        PreviewContent::None => None,
    }
}
