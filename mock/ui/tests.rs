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
        assert_eq!(reg_labels.first().map(String::as_str), Some("タグを編集"));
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
    for bad in ["transform=", "stroke=", "fill=\"none\"", "<rect", "<circle"] {
        assert!(!svg.contains(bad), "unexpected {bad} in {svg}");
    }
}

#[test]
fn click_replace_symbolic_svg_has_single_baked_arrow_path() {
    let svg_path =
        super::resource_icon_root().join("click-replace-symbolic.svg");
    let svg = std::fs::read_to_string(&svg_path).unwrap();
    assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
    for bad in ["transform=", "stroke=", "fill=\"none\"", "<rect", "<circle"] {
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
