//! Bundled icon theme setup and GTK image builders.

use std::path::{Path, PathBuf};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::prelude::*;

pub(super) fn resource_icon_root() -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("resource/icon");
    if base.exists() {
        base
    } else {
        PathBuf::from("resource/icon")
    }
}

fn file_icon_image(path: &Path, name: &str, size: i32) -> gtk::Image {
    let file = gio::File::for_path(path);
    let icon = gio::FileIcon::new(&file);
    let img = gtk::Image::from_gicon(&icon);
    img.set_widget_name(name);
    img.set_pixel_size(size);
    img
}

pub fn bundled_icon_theme_dir() -> PathBuf {
    resource_icon_root().join("theme")
}

pub fn install_default_icon_theme() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let Some(display) = gdk::Display::default() else {
            return;
        };
        let theme = gtk::IconTheme::for_display(&display);
        theme.add_search_path(bundled_icon_theme_dir());
        gtk::Settings::for_display(&display)
            .set_gtk_icon_theme_name(Some("Adwaita"));
    });
}

pub fn resource_icon_image(
    filename: &str,
    name: &str,
    size: i32,
) -> gtk::Image {
    file_icon_image(&resource_icon_root().join(filename), name, size)
}

pub fn bundled_adwaita_icon_image(
    rel_path: &str,
    name: &str,
    size: i32,
) -> gtk::Image {
    let path = bundled_icon_theme_dir()
        .join("Adwaita/symbolic")
        .join(rel_path);
    file_icon_image(&path, name, size)
}

pub fn arrow_up_icon(size: i32) -> gtk::Image {
    resource_icon_image("arrow-symbolic.svg", "arrow-up-icon", size)
}

pub fn arrow_down_icon(size: i32) -> gtk::Image {
    let img =
        resource_icon_image("arrow-symbolic.svg", "arrow-down-icon", size);
    img.add_css_class("icon-rotate-down");
    img
}

pub fn replace_arrow_icon(size: i32) -> gtk::Image {
    let img =
        resource_icon_image("arrow-symbolic.svg", "click-replace-icon", size);
    img.add_css_class("icon-rotate-replace");
    img
}

pub fn func_min_icon(size: i32) -> gtk::Image {
    bundled_adwaita_icon_image(
        "places/folder-download-symbolic.svg",
        "func-min-icon",
        size,
    )
}

pub fn func_max_icon(size: i32) -> gtk::Image {
    let img = bundled_adwaita_icon_image(
        "places/folder-download-symbolic.svg",
        "func-max-icon",
        size,
    );
    img.add_css_class("icon-rotate-max");
    img
}

pub fn func_icon(
    func: crate::query_bar::QueryFunc,
    size: i32,
) -> Option<gtk::Image> {
    match func {
        crate::query_bar::QueryFunc::Max => Some(func_max_icon(size)),
        crate::query_bar::QueryFunc::Min => Some(func_min_icon(size)),
        _ => None,
    }
}

pub fn func_menu_content(
    func: crate::query_bar::QueryFunc,
    size: i32,
) -> Option<gtk::Box> {
    let icon = func_icon(func, size)?;
    let suffix = match func {
        crate::query_bar::QueryFunc::Max => "(max)",
        crate::query_bar::QueryFunc::Min => "(min)",
        _ => return None,
    };
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    row.append(&icon);
    row.append(&gtk::Label::new(Some(suffix)));
    Some(row)
}

/// Build a `gtk::Image` from `gicon` if resolvable, else `fallback_theme`.
pub fn resolve_gicon_image(
    gicon: Option<&gio::Icon>,
    fallback_theme: &str,
    px: i32,
) -> gtk::Image {
    let usable = gicon.filter(|icon| {
        gdk::Display::default()
            .map(|d| gtk::IconTheme::for_display(&d))
            .is_some_and(|theme| theme.has_gicon(*icon))
    });
    let img = match usable {
        Some(icon) => gtk::Image::from_gicon(icon),
        None => gtk::Image::from_icon_name(fallback_theme),
    };
    img.set_pixel_size(px);
    img
}
