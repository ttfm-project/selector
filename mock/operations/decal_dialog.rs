pub(super) mod decal;
pub(super) mod dir_drop;

use relm4::gtk;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;

pub use self::decal::build_decal_modal_form;
pub use self::dir_drop::{build_dir_drop_modal_form, DirDropChoice};
use crate::kit::identicon::always_icon_tag_widget_for_text;
use crate::kit::stack_icon_with_badge;

pub const AUTO_TYPE_MODE_THRESHOLD: usize = 12;

pub enum DecalSide {
    Single {
        title: String,
        icon: gtk::Widget,
        kind_icon: Option<gtk::Widget>,
    },
    Stack {
        titles: Vec<String>,
    },
}

#[cfg(test)]
impl DecalSide {
    pub fn single_icon(title: &str, icon_name: &str) -> Self {
        let img = gtk::Image::from_icon_name(icon_name);
        img.set_pixel_size(32);
        Self::Single {
            title: title.to_string(),
            icon: img.upcast(),
            kind_icon: None,
        }
    }

    pub fn single_with_kind(
        title: &str,
        icon_name: &str,
        kind_icon: gtk::Widget,
    ) -> Self {
        let img = gtk::Image::from_icon_name(icon_name);
        img.set_pixel_size(32);
        Self::Single {
            title: title.to_string(),
            icon: img.upcast(),
            kind_icon: Some(kind_icon),
        }
    }
}

fn build_mini_card(side: &DecalSide, compact: bool) -> gtk::Widget {
    let card =
        gtk::Box::new(gtk::Orientation::Vertical, if compact { 4 } else { 6 });
    card.add_css_class("decal-mini-card");
    card.set_size_request(if compact { 112 } else { 156 }, -1);
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);

    let (icon_widget, title_widget, tooltip, kind_badge): (
        gtk::Widget,
        gtk::Widget,
        String,
        Option<gtk::Widget>,
    ) = match side {
        DecalSide::Single {
            title,
            icon,
            kind_icon,
        } => {
            icon.add_css_class("decal-mini-card-icon");
            icon.set_halign(gtk::Align::Center);
            icon.set_valign(gtk::Align::Center);

            let title_widget: gtk::Widget = if let Some(row) =
                always_icon_tag_widget_for_text(title, gtk::Align::Center)
            {
                if let Some(head) = row.first_child() {
                    head.add_css_class("decal-mini-card-label");
                }
                row.upcast()
            } else {
                let lbl = gtk::Label::new(Some(title));
                lbl.add_css_class("decal-mini-card-label");
                lbl.set_ellipsize(pango::EllipsizeMode::Middle);
                lbl.set_max_width_chars(if compact { 11 } else { 16 });
                lbl.set_halign(gtk::Align::Center);
                lbl.upcast()
            };
            (icon.clone(), title_widget, title.clone(), kind_icon.clone())
        }
        DecalSide::Stack { titles } => {
            card.add_css_class("decal-mini-card-stack");
            let icon = stack_icon_with_badge(
                if compact { 26 } else { 32 },
                titles.len(),
            );

            let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            title_row.set_halign(gtk::Align::Center);
            let first = titles.first().map(String::as_str).unwrap_or("");
            if let Some(row) =
                always_icon_tag_widget_for_text(first, gtk::Align::Center)
            {
                if let Some(head) = row.first_child() {
                    head.add_css_class("decal-mini-card-label");
                }
                title_row.append(&row);
            } else {
                let first_lbl = gtk::Label::new(Some(first));
                first_lbl.add_css_class("decal-mini-card-label");
                first_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
                first_lbl.set_max_width_chars(if compact { 9 } else { 13 });
                title_row.append(&first_lbl);
            }
            let dots_lbl = gtk::Label::new(Some("..."));
            dots_lbl.add_css_class("decal-mini-card-label");
            title_row.append(&dots_lbl);

            (icon.upcast(), title_row.upcast(), titles.join("\n"), None)
        }
    };
    card.set_tooltip_text(Some(&tooltip));
    card.append(&icon_widget);
    card.append(&title_widget);

    let Some(badge) = kind_badge else {
        return card.upcast();
    };
    let overlay = gtk::Overlay::new();
    overlay.set_halign(gtk::Align::Center);
    overlay.set_valign(gtk::Align::Center);
    overlay.set_child(Some(&card));
    let tab = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tab.set_widget_name("decal-mini-kind-tab");
    tab.add_css_class("decal-mini-kind-tab");
    tab.set_halign(gtk::Align::Start);
    tab.set_valign(gtk::Align::Start);
    tab.set_can_target(false);
    tab.append(&badge);
    overlay.add_overlay(&tab);
    overlay.upcast()
}

pub(crate) fn build_direction_cards(
    from: &DecalSide,
    to: &DecalSide,
    compact: bool,
) -> (gtk::Box, gtk::Label) {
    let row = gtk::Box::new(
        gtk::Orientation::Horizontal,
        if compact { 8 } else { 14 },
    );
    row.set_widget_name("decal-direction-cards");
    row.add_css_class("decal-direction-cards");
    row.set_halign(gtk::Align::Center);

    let arrow_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    arrow_col.set_size_request(if compact { 38 } else { 58 }, -1);
    arrow_col.set_halign(gtk::Align::Center);
    arrow_col.set_valign(gtk::Align::Center);

    let arrow = gtk::Label::new(Some("→"));
    arrow.add_css_class("decal-arrow-glyph");
    arrow.set_halign(gtk::Align::Center);

    let count_lbl = gtk::Label::new(None);
    count_lbl.set_widget_name("decal-selected-count");
    count_lbl.add_css_class("decal-arrow-count");
    count_lbl.set_halign(gtk::Align::Center);

    arrow_col.append(&arrow);
    arrow_col.append(&count_lbl);

    row.append(&build_mini_card(from, compact));
    row.append(&arrow_col);
    row.append(&build_mini_card(to, compact));
    (row, count_lbl)
}

pub fn build_decal_side(
    items: &[ttfm::Item],
    icon_for: impl FnOnce(&ttfm::Item, i32) -> gtk::Widget,
) -> DecalSide {
    match items {
        [only] => DecalSide::Single {
            title: crate::domain::tags::item_title(only),
            icon: icon_for(only, 32),
            kind_icon: Some(
                crate::kit::identicon::item_card_tab_content(only, 13).upcast(),
            ),
        },
        many => DecalSide::Stack {
            titles: many.iter().map(crate::domain::tags::item_title).collect(),
        },
    }
}

pub fn gtk_label(text: &str) -> gtk::Label {
    gtk::Label::new(Some(text))
}
