//! Shared right-click context menus for Tag and Type chips.

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::dnd::{self, Origin, Payload, Zone};
use super::gtk_ext::context_menu;
use super::overlay::Panel;
use super::{Tx, UiShell};
use crate::app::{ChipTarget, Msg, QueryApplyMode};
use crate::domain::tags::{
    can_delete_library_type, can_replace_tag, is_meta_wildcard_tag,
    tag_definition_query, type_definition_query,
};

fn four_action_menu(
    panel: &Panel,
    tx: &Tx,
    replace: Msg,
    append: Msg,
    stage: Msg,
    focus: Msg,
) -> gtk::Box {
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
    menu.append(&panel.button("クエリ入れ替え (↑)", tx, replace));
    menu.append(&panel.button("クエリへ & 追加", tx, append));
    menu.append(&panel.button("下ペインへ仮置き", tx, stage));
    menu.append(&panel.button("詳細を表示", tx, focus));
    menu
}

/// Attach the shared right-click context menu for tag chips/cards.
pub fn tag_menu(
    widget: &impl IsA<gtk::Widget>,
    shell: &UiShell,
    tag: TypedTag,
    origin: Origin,
    removable: bool,
) {
    tag_menu_with_mode(widget, shell, tag, origin, removable, false);
}

/// Attach the shared right-click context menu for tag chips with edit mode.
pub fn tag_menu_with_mode(
    widget: &impl IsA<gtk::Widget>,
    shell: &UiShell,
    tag: TypedTag,
    origin: Origin,
    removable: bool,
    label_only: bool,
) {
    context_menu(widget, shell, move |panel, tx| {
        if dnd::is_drag_blocked() {
            return Some(build_tag_menu_readonly(panel, tx, tag.clone()));
        }
        Some(build_tag_menu_with_mode(
            panel,
            tx,
            tag.clone(),
            origin,
            removable,
            label_only,
        ))
    });
}

/// Build the read-only menu for tag chips during Delete Preview Mode.
pub fn build_tag_menu_readonly(
    panel: &Panel,
    tx: &Tx,
    tag: TypedTag,
) -> gtk::Box {
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
    menu.append(&panel.button("フォーカス", tx, Msg::FocusTag(tag.clone())));
    menu.append(&panel.button("コピー", tx, Msg::CopyText(tag.to_string())));
    menu
}

/// Build the vertical menu box for tag actions.
pub fn build_tag_menu(
    panel: &Panel,
    tx: &Tx,
    tag: TypedTag,
    origin: Origin,
    removable: bool,
) -> gtk::Box {
    build_tag_menu_with_mode(panel, tx, tag, origin, removable, false)
}

/// Build the vertical menu box for tag actions, labeling label-only edit.
pub fn build_tag_menu_with_mode(
    panel: &Panel,
    tx: &Tx,
    tag: TypedTag,
    origin: Origin,
    removable: bool,
    label_only: bool,
) -> gtk::Box {
    let menu = four_action_menu(
        panel,
        tx,
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Tags(vec![tag.clone()]),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::And,
            target: ChipTarget::Tags(vec![tag.clone()]),
        },
        Msg::Dropped(Payload::Tag(tag.clone(), origin), Zone::Stage),
        Msg::FocusTag(tag.clone()),
    );
    if !is_meta_wildcard_tag(&tag) {
        menu.append(&panel.button(
            "アイテムとして表示",
            tx,
            Msg::SetQuery(tag_definition_query(&tag)),
        ));
    }
    if !is_meta_wildcard_tag(&tag) && can_replace_tag(&tag.tag_type()) {
        let edit_label = if label_only {
            "Labelを編集"
        } else {
            "タグを編集"
        };
        menu.prepend(&panel.button(
            edit_label,
            tx,
            Msg::StartEditTag {
                tag: tag.clone(),
                origin,
                label_only,
            },
        ));
    }
    menu.append(&panel.button("コピー", tx, Msg::CopyText(tag.to_string())));
    if removable {
        let remove = Msg::Dropped(Payload::Tag(tag, origin), Zone::Trash);
        menu.append(&panel.button("タグを外す", tx, remove));
    }
    menu
}

/// Build the vertical menu box for Type actions.
pub fn build_type_menu(panel: &Panel, tx: &Tx, tag_type: TagType) -> gtk::Box {
    let query = format!("{tag_type}:");
    let payload = Payload::Type(tag_type.clone(), Origin::Library);
    let menu = four_action_menu(
        panel,
        tx,
        Msg::SetQuery(query.clone()),
        Msg::AppendQuery("&".into(), query),
        Msg::Dropped(payload, Zone::Stage),
        Msg::FocusType(tag_type.clone()),
    );
    if can_delete_library_type(&tag_type) {
        menu.prepend(&panel.button(
            "Typeを編集",
            tx,
            Msg::StartEditType(tag_type.clone()),
        ));
    }
    menu.append(&panel.button(
        "アイテムとして表示",
        tx,
        Msg::SetQuery(type_definition_query(&tag_type)),
    ));
    menu
}

/// Build the read-only menu for Type chips during Delete Preview Mode.
pub fn build_type_menu_readonly(
    panel: &Panel,
    tx: &Tx,
    tag_type: TagType,
) -> gtk::Box {
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
    menu.append(&panel.button("フォーカス", tx, Msg::FocusType(tag_type)));
    menu
}

/// Attach the shared right-click context menu for type chips.
pub fn type_menu(
    widget: &impl IsA<gtk::Widget>,
    shell: &UiShell,
    tag_type: TagType,
) {
    context_menu(widget, shell, move |panel, tx| {
        if dnd::is_drag_blocked() {
            return Some(build_type_menu_readonly(panel, tx, tag_type.clone()));
        }
        Some(build_type_menu(panel, tx, tag_type.clone()))
    });
}
