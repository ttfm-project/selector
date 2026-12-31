//! Shared GTK primitives, styling, DnD, overlays, and window helpers.
//!
//! No `Db`, `QueryCompleter`, or `TagCatalog` dependencies belong under `kit`.

pub mod dialogs;
pub mod dnd;
pub mod gtk_ext;
pub mod history_scale;
pub mod icon_picker;
pub mod icons;
pub mod identicon;
pub mod overlay;
pub mod style;
pub mod tag_menus;
pub mod tag_shape;
pub mod window;
pub mod wrap_box;

pub use self::gtk_ext::{
    ancestor, button, clear, context_menu, focused_within, icon_button,
    on_click, scrolled, set_class, stack_icon_widget, stack_icon_with_badge,
};
pub use self::icons::{
    arrow_down_icon, arrow_up_icon, func_icon, func_menu_content,
    install_default_icon_theme, replace_arrow_icon, resource_icon_image,
};
#[cfg(test)]
pub use self::icons::{bundled_icon_theme_dir, func_max_icon, func_min_icon};
use self::overlay::Panel;
pub use self::tag_menus::{
    build_tag_menu, build_type_menu, tag_menu, tag_menu_with_mode, type_menu,
};
#[cfg(test)]
pub use self::tag_menus::{build_tag_menu_readonly, build_type_menu_readonly};
use crate::app::Msg;

pub type Tx = relm4::Sender<Msg>;

/// Lightweight UI event/overlay handle without database access.
#[derive(Clone)]
pub struct UiShell {
    pub tx: Tx,
    pub panel: Panel,
}

#[cfg(test)]
mod tests;
