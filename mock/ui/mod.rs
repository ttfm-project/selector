pub mod adder;
pub mod bar;
pub mod block;
pub mod decal_dialog;
pub mod dialogs;
pub mod dnd;
pub mod history_scale;
pub mod icon_picker;
pub mod identicon;
pub mod items;
pub mod left_pane;
pub mod overlay;
pub mod preview;
pub mod side;
pub mod stage;
pub mod style;
pub mod tag_editor;
pub mod window;
pub mod wrap_box;

use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::prelude::*;

use ttfm::{TagType, TypedTag};

use self::dnd::{Origin, Payload, Zone};
use self::overlay::Panel;
use crate::app::{ChipTarget, Msg, QueryApplyMode};
use crate::model::db::Db;
use crate::model::tags::{
    can_replace_tag, is_meta_wildcard_tag, tag_definition_query,
    type_definition_query,
};

pub type Tx = relm4::Sender<Msg>;

#[derive(Clone)]
pub struct Ctx {
    pub tx: Tx,
    pub db: Rc<Db>,
    pub panel: Panel,
}

pub fn on_click(button: &gtk::Button, tx: &Tx, msg: Msg) {
    let tx = tx.clone();
    button.connect_clicked(move |_| tx.emit(msg.clone()));
}

pub fn button(label: &str, tx: &Tx, msg: Msg) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    on_click(&button, tx, msg);
    button
}

pub fn icon_button(icon: &str, tip: &str, tx: &Tx, msg: Msg) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(tip));
    on_click(&button, tx, msg);
    button
}

fn resource_icon_root() -> std::path::PathBuf {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resource/icon");
    if base.exists() {
        base
    } else {
        std::path::PathBuf::from("resource/icon")
    }
}

fn file_icon_image(
    path: &std::path::Path,
    name: &str,
    size: i32,
) -> gtk::Image {
    let file = gio::File::for_path(path);
    let icon = gio::FileIcon::new(&file);
    let img = gtk::Image::from_gicon(&icon);
    img.set_widget_name(name);
    img.set_pixel_size(size);
    img
}

pub fn bundled_icon_theme_dir() -> std::path::PathBuf {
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

pub fn replace_arrow_icon(size: i32) -> gtk::Image {
    resource_icon_image(
        "click-replace-symbolic.svg",
        "click-replace-icon",
        size,
    )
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
    func: crate::model::query::QueryFunc,
    size: i32,
) -> Option<gtk::Image> {
    match func {
        crate::model::query::QueryFunc::Max => Some(func_max_icon(size)),
        crate::model::query::QueryFunc::Min => Some(func_min_icon(size)),
        _ => None,
    }
}

pub fn func_menu_content(
    func: crate::model::query::QueryFunc,
    size: i32,
) -> Option<gtk::Box> {
    let icon = func_icon(func, size)?;
    let suffix = match func {
        crate::model::query::QueryFunc::Max => "(max)",
        crate::model::query::QueryFunc::Min => "(min)",
        _ => return None,
    };
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    row.append(&icon);
    row.append(&gtk::Label::new(Some(suffix)));
    Some(row)
}

pub fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

pub fn focused_within(widget: &impl IsA<gtk::Widget>) -> bool {
    widget.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
}

pub fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn scrolled(
    child: &impl IsA<gtk::Widget>,
    horizontal: bool,
) -> gtk::ScrolledWindow {
    let (auto, never) = (gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    let scroller = gtk::ScrolledWindow::new();
    if horizontal {
        scroller.set_policy(auto, never);
    } else {
        scroller.set_policy(never, auto);
    }
    scroller.set_propagate_natural_width(false);
    scroller.set_hexpand(horizontal);
    scroller.set_vexpand(!horizontal);
    scroller.set_child(Some(child));
    scroller
}

pub fn ancestor(
    widget: &gtk::Widget,
    matches: impl Fn(&gtk::Widget) -> bool,
) -> Option<gtk::Widget> {
    let mut current = Some(widget.clone());
    while let Some(node) = current {
        if matches(&node) {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

/// Attach the shared right-click context menu for tag chips/cards.
pub fn tag_menu(
    widget: &impl IsA<gtk::Widget>,
    ctx: &Ctx,
    tag: TypedTag,
    origin: Origin,
    removable: bool,
) {
    context_menu(widget, ctx, move |panel, tx| {
        if dnd::is_drag_blocked() {
            return Some(build_tag_menu_readonly(panel, tx, tag.clone()));
        }
        Some(build_tag_menu(panel, tx, tag.clone(), origin, removable))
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

/// Build the vertical menu box for tag actions (`Replace`, `Append`, `Stage`,
/// `Focus`, `ShowAsItem`, `Copy`, and optional `Untag`).
pub fn build_tag_menu(
    panel: &Panel,
    tx: &Tx,
    tag: TypedTag,
    origin: Origin,
    removable: bool,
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
        menu.prepend(&panel.button(
            "タグを編集",
            tx,
            Msg::StartEditTag {
                tag: tag.clone(),
                origin,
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

/// Build the vertical menu box for Type actions (`Replace`, `Append`, `Stage`,
/// `Focus`, and `ShowAsItem`).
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
pub fn type_menu(widget: &impl IsA<gtk::Widget>, ctx: &Ctx, tag_type: TagType) {
    context_menu(widget, ctx, move |panel, tx| {
        if dnd::is_drag_blocked() {
            return Some(build_type_menu_readonly(panel, tx, tag_type.clone()));
        }
        Some(build_type_menu(panel, tx, tag_type.clone()))
    });
}

/// Attach a secondary-click floating menu builder to `widget`.
pub fn context_menu(
    widget: &impl IsA<gtk::Widget>,
    ctx: &Ctx,
    build: impl Fn(&Panel, &Tx) -> Option<gtk::Box> + 'static,
) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    let Ctx { panel, tx, .. } = ctx.clone();
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let (Some(menu), Some(anchor)) = (build(&panel, &tx), gesture.widget())
        else {
            return;
        };
        panel.open(&anchor, x, y, &menu);
    });
    widget.add_controller(click);
}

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

fn draw_stack_icon(
    cr: &gtk::cairo::Context,
    fg: gdk::RGBA,
    width: i32,
    height: i32,
) {
    let side = f64::from(width.min(height));
    let box_sz = side * 0.54;
    let step = side * 0.16;
    let base_x = (f64::from(width) - box_sz - step * 2.0) * 0.5;
    let base_y = (f64::from(height) - box_sz - step * 2.0) * 0.5;
    cr.set_line_width((side * 0.065).max(1.3));
    for layer in [2.0, 1.0, 0.0] {
        let x = base_x + layer * step;
        let y = base_y + (2.0 - layer) * step;
        cr.rectangle(x, y, box_sz, box_sz);
        cr.set_source_rgba(0.18, 0.24, 0.34, 0.92);
        // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
        let _ = cr.fill_preserve();
        cr.set_source_rgba(
            f64::from(fg.red()),
            f64::from(fg.green()),
            f64::from(fg.blue()),
            0.9,
        );
        // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
        let _ = cr.stroke();
    }
}

/// Build a DrawingArea painting the 3-layered square stack icon at `size` px.
pub fn stack_icon_widget(size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_draw_func(|area, cr, w, h| {
        draw_stack_icon(cr, area.color(), w, h)
    });
    area
}

/// Build a centered stack icon with a top-right item-count badge overlay.
pub fn stack_icon_with_badge(size: i32, count: usize) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    overlay.set_halign(gtk::Align::Center);
    overlay.set_valign(gtk::Align::Center);

    let icon = stack_icon_widget(size);
    icon.set_margin_start(10);
    icon.set_margin_end(10);
    overlay.set_child(Some(&icon));

    let badge = gtk::Label::new(Some(&count.to_string()));
    badge.set_widget_name("stack-count-badge");
    badge.add_css_class("decal-stack-badge");
    badge.set_halign(gtk::Align::End);
    badge.set_valign(gtk::Align::Start);
    overlay.add_overlay(&badge);
    overlay
}

#[cfg(test)]
mod tests {
    use relm4::gtk;
    use relm4::gtk::prelude::*;
    use ttfm::types::SType;
    use ttfm::{TagType, TypedTag};

    use super::dnd::Origin;
    use super::overlay::Panel;
    use super::{
        build_tag_menu, build_tag_menu_readonly, build_type_menu_readonly,
    };
    use crate::app::Msg;
    use crate::model::tags::parse_tag;

    #[test]
    fn build_tag_menu_omits_show_as_item_for_meta_wildcards() {
        crate::on_gtk_thread(|| {
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);

            let labels = |menu: &gtk::Box| -> Vec<String> {
                let mut out = Vec::new();
                let mut child = menu.first_child();
                while let Some(w) = child {
                    if let Some(btn) = w.downcast_ref::<gtk::Button>() {
                        out.push(btn.label().unwrap_or_default().to_string());
                    }
                    child = w.next_sibling();
                }
                out
            };

            let tag_all = TypedTag::new(SType::TypedTag, "*");
            let type_all = TypedTag::new(SType::Type, "*");
            let regular = parse_tag("status:todo").unwrap();

            assert!(!labels(&build_tag_menu(
                &panel,
                &tx,
                tag_all,
                Origin::Library,
                false
            ))
            .iter()
            .any(|l| l == "アイテムとして表示"));
            assert!(!labels(&build_tag_menu(
                &panel,
                &tx,
                type_all,
                Origin::Library,
                false
            ))
            .iter()
            .any(|l| l == "アイテムとして表示"));
            let reg_labels = labels(&build_tag_menu(
                &panel,
                &tx,
                regular,
                Origin::Library,
                false,
            ));
            assert_eq!(
                reg_labels.first().map(String::as_str),
                Some("タグを編集")
            );
            assert!(reg_labels.iter().any(|l| l == "アイテムとして表示"));

            let ro_tag = labels(&build_tag_menu_readonly(
                &panel,
                &tx,
                parse_tag("project:a").unwrap(),
            ));
            assert_eq!(ro_tag, vec!["フォーカス", "コピー"]);

            let ro_type = labels(&build_type_menu_readonly(
                &panel,
                &tx,
                TagType::from("project"),
            ));
            assert_eq!(ro_type, vec!["フォーカス"]);
        });
    }

    #[test]
    fn bundled_adwaita_theme_and_fixed_arrow_icons_are_available() {
        let theme_dir = super::bundled_icon_theme_dir().join("Adwaita");
        assert!(theme_dir.join("index.theme").is_file());
        assert!(theme_dir.join("COPYING").is_file());

        let expected = [
            "actions/action-unavailable-symbolic.svg",
            "actions/document-edit-symbolic.svg",
            "actions/document-open-recent-symbolic.svg",
            "actions/document-open-symbolic.svg",
            "actions/document-save-symbolic.svg",
            "actions/edit-clear-symbolic.svg",
            "actions/edit-cut-symbolic.svg",
            "actions/edit-redo-symbolic.svg",
            "actions/edit-undo-symbolic.svg",
            "actions/go-down-symbolic.svg",
            "actions/go-next-symbolic.svg",
            "actions/go-previous-symbolic.svg",
            "actions/go-up-symbolic.svg",
            "actions/list-add-symbolic.svg",
            "actions/object-select-symbolic.svg",
            "actions/system-search-symbolic.svg",
            "actions/view-app-grid-symbolic.svg",
            "actions/view-fullscreen-symbolic.svg",
            "actions/view-grid-symbolic.svg",
            "actions/view-list-symbolic.svg",
            "actions/view-pin-symbolic.svg",
            "actions/view-restore-symbolic.svg",
            "categories/preferences-system-symbolic.svg",
            "devices/input-keyboard-symbolic.svg",
            "emotes/emote-love-symbolic.svg",
            "legacy/emblem-system-symbolic.svg",
            "legacy/text-editor-symbolic.svg",
            "mimetypes/application-x-addon-symbolic.svg",
            "mimetypes/text-x-generic-symbolic.svg",
            "mimetypes/ttfm-item-symbolic.svg",
            "places/folder-documents-symbolic.svg",
            "places/folder-download-symbolic.svg",
            "places/folder-pictures-symbolic.svg",
            "places/folder-symbolic.svg",
            "places/user-home-symbolic.svg",
            "places/user-trash-symbolic.svg",
            "status/avatar-default-symbolic.svg",
            "status/dialog-warning-symbolic.svg",
            "status/starred-symbolic.svg",
            "status/system-lock-screen-symbolic.svg",
            "ui/radio-checked-symbolic.svg",
            "ui/radio-symbolic.svg",
            "ui/window-close-symbolic.svg",
            "ui/window-maximize-symbolic.svg",
            "ui/window-minimize-symbolic.svg",
            "ui/window-restore-symbolic.svg",
        ];
        for rel in expected {
            assert!(
                theme_dir.join("symbolic").join(rel).is_file(),
                "missing bundled SVG: {rel}"
            );
        }

        crate::on_gtk_thread(|| {
            use super::gdk;

            super::install_default_icon_theme();
            let display = gdk::Display::default().unwrap();
            let theme = gtk::IconTheme::for_display(&display);
            assert_eq!(theme.theme_name().as_str(), "Adwaita");
            for name in [
                "folder-download-symbolic",
                "folder-pictures-symbolic",
                "go-up-symbolic",
                "user-home-symbolic",
                "view-pin-symbolic",
                "object-select-symbolic",
                "text-x-generic-symbolic",
                "ttfm-item-symbolic",
                "avatar-default-symbolic",
                "emblem-system-symbolic",
                "application-x-addon-symbolic",
                "text-editor-symbolic",
                "view-fullscreen-symbolic",
                "view-restore-symbolic",
                "emote-love-symbolic",
            ] {
                assert!(theme.has_icon(name), "missing theme icon: {name}");
            }

            let replace = super::replace_arrow_icon(14);
            assert_eq!(replace.widget_name(), "click-replace-icon");
            assert!(!replace.has_css_class("icon-rotate-replace"));
            let file_icon = replace
                .gicon()
                .and_downcast::<super::gio::FileIcon>()
                .expect("replace icon must use FileIcon");
            let base = file_icon
                .file()
                .basename()
                .and_then(|p| p.to_str().map(str::to_owned));
            assert_eq!(base.as_deref(), Some("click-replace-symbolic.svg"));

            let min = super::func_min_icon(14);
            assert_eq!(min.widget_name(), "func-min-icon");
            assert!(!min.has_css_class("icon-rotate-max"));
            assert!(min.gicon().is_some());

            let max = super::func_max_icon(14);
            assert_eq!(max.widget_name(), "func-max-icon");
            assert!(max.has_css_class("icon-rotate-max"));
            assert!(max.gicon().is_some());
        });
    }

    #[test]
    fn dice_symbolic_svg_has_single_evenodd_fill_path() {
        let svg_path = super::resource_icon_root().join("dice-symbolic.svg");
        let svg = std::fs::read_to_string(&svg_path).unwrap();
        assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
        assert!(svg.contains("fill-rule=\"evenodd\""), "{svg}");
        for bad in ["stroke=", "fill=\"none\"", "<rect", "<circle"] {
            assert!(!svg.contains(bad), "unexpected {bad} in {svg}");
        }
    }

    #[test]
    fn ttfm_item_symbolic_svg_has_single_baked_path() {
        let svg_path = super::bundled_icon_theme_dir()
            .join("Adwaita/symbolic/mimetypes/ttfm-item-symbolic.svg");
        let svg = std::fs::read_to_string(&svg_path).unwrap();
        assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
        for bad in
            ["transform=", "stroke=", "fill=\"none\"", "<rect", "<circle"]
        {
            assert!(!svg.contains(bad), "unexpected {bad} in {svg}");
        }
    }

    #[test]
    fn click_replace_symbolic_svg_has_single_baked_arrow_path() {
        let svg_path =
            super::resource_icon_root().join("click-replace-symbolic.svg");
        let svg = std::fs::read_to_string(&svg_path).unwrap();
        assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
        for bad in
            ["transform=", "stroke=", "fill=\"none\"", "<rect", "<circle"]
        {
            assert!(!svg.contains(bad), "unexpected {bad} in {svg}");
        }
        crate::on_gtk_thread(move || {
            use super::gio;

            let paintable = gtk::IconPaintable::for_file(
                &gio::File::for_path(&svg_path),
                16,
                1,
            );
            assert!(paintable.file().is_some());
        });
    }
}
