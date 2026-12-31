use std::path::{Path, PathBuf};

use relm4::gtk;
use relm4::gtk::gdk;

pub const MOCK_CSS: &str = concat!(
    include_str!("style/base.css"),
    "\n",
    include_str!("style/chips.css"),
    "\n",
    include_str!("style/query_bar.css"),
    "\n",
    include_str!("style/left_pane.css"),
    "\n",
    include_str!("style/items.css"),
    "\n",
    include_str!("style/side_pane.css"),
    "\n",
    include_str!("style/stage.css"),
    "\n",
    include_str!("style/trash.css"),
    "\n",
    include_str!("style/overlays.css"),
    "\n",
    include_str!("style/path_card.css"),
    "\n",
    include_str!("style/focus.css"),
);

pub fn theme_dir() -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resource/theme/selector/gtk-4.0");
    if base.exists() {
        base
    } else {
        PathBuf::from("resource/theme/selector/gtk-4.0")
    }
}

pub fn is_dark_theme() -> bool {
    if let Ok(theme) = std::env::var("GTK_THEME") {
        let lower = theme.to_ascii_lowercase();
        if lower.ends_with(":dark") || lower.ends_with("-dark") {
            return true;
        }
        if lower.ends_with(":light") {
            return false;
        }
    }
    if let Some(display) = gdk::Display::default() {
        let settings = gtk::Settings::for_display(&display);
        if settings.is_gtk_application_prefer_dark_theme() {
            return true;
        }
        if let Some(name) = settings.gtk_theme_name() {
            let lower = name.to_ascii_lowercase();
            return lower.ends_with("-dark") || lower.ends_with(":dark");
        }
    }
    false
}

pub fn tag_palette() -> super::tag_shape::TagShapePalette {
    super::tag_shape::TagShapePalette::for_theme(is_dark_theme())
}

pub fn load_css() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let css_file = if is_dark_theme() {
        "gtk-dark.css"
    } else {
        "gtk.css"
    };
    let theme_path = theme_dir().join(css_file);
    let theme_provider = gtk::CssProvider::new();
    theme_provider.load_from_path(&theme_path);
    gtk::style_context_add_provider_for_display(
        &display,
        &theme_provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION - 1,
    );

    let provider = gtk::CssProvider::new();
    provider.load_from_string(MOCK_CSS);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

#[cfg(test)]
mod tests;
