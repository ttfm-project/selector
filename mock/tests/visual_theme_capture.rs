use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use super::helpers::{capture_widget_png, named, pump, pump_layout, ScopedCss};
use crate::app::{App, Msg};
use crate::domain::db::Db;
use crate::domain::dnd::{Origin, Payload};
use crate::domain::tags::parse_tag;
use crate::kit::dnd;
use crate::kit::style;
use crate::kit::tag_shape::{
    make_inline_entry, HalfEditMode, TagShape, TagShapeKind,
};
use crate::operations::decal::collect_decal_entries;
use crate::operations::decal_dialog::{
    build_decal_modal_form, build_decal_side,
};
use crate::stage::Staged;
use crate::test_support::TempHome;

const CAPTURE_BG_CSS: &str = "\
.visual-capture-bg { \
    background-color: @theme_bg_color; \
    color: @theme_fg_color; \
}";

fn snap(dir: &PathBuf, name: &str, widget: &gtk::Widget) {
    let path = dir.join(name);
    let had_bg = widget.has_css_class("visual-capture-bg");
    if !had_bg {
        widget.add_css_class("visual-capture-bg");
    }
    let mut last_err = String::new();
    for _ in 0..8 {
        widget.queue_draw();
        pump(Duration::from_millis(45));
        match capture_widget_png(widget, &path) {
            Ok((w, h)) if w > 0 && h > 0 => {
                if !had_bg {
                    widget.remove_css_class("visual-capture-bg");
                }
                return;
            }
            Ok((w, h)) => last_err = format!("zero size {w}x{h}"),
            Err(err) => last_err = err,
        }
    }
    if !had_bg {
        widget.remove_css_class("visual-capture-bg");
    }
    panic!("capture {name} failed: {last_err}");
}

fn capture_inline_edit_preview(dir: &PathBuf) {
    let pal = style::tag_palette();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_margin_top(14);
    row.set_margin_bottom(14);
    row.set_margin_start(18);
    row.set_margin_end(18);
    row.set_halign(gtk::Align::Center);
    row.set_valign(gtk::Align::Center);

    let ty_shape = TagShape::new(TagShapeKind::Tag, 26.0);
    ty_shape.add_css_class("tag-shape-md");
    ty_shape.set_style(
        pal.split_chip()
            .with_half_edit(HalfEditMode::EditType, pal.half_edit_stroke()),
    );
    let ty_entry = make_inline_entry("status", "tag-shape-md");
    let ty_lbl = gtk::Label::new(Some("todo"));
    ty_lbl.add_css_class("tag-shape-label");
    ty_shape.set_type_child(Some(&ty_entry));
    ty_shape.set_label_child(Some(&ty_lbl));

    let lbl_shape = TagShape::new(TagShapeKind::Tag, 26.0);
    lbl_shape.add_css_class("tag-shape-md");
    lbl_shape.set_style(
        pal.split_chip()
            .with_half_edit(HalfEditMode::EditLabel, pal.half_edit_stroke()),
    );
    let lbl_ty = gtk::Label::new(Some("size"));
    lbl_ty.add_css_class("tag-shape-type");
    let lbl_entry = make_inline_entry(">100", "tag-shape-md");
    lbl_shape.set_type_child(Some(&lbl_ty));
    lbl_shape.set_label_child(Some(&lbl_entry));

    row.append(&ty_shape);
    row.append(&lbl_shape);

    let _guard = crate::test_window(360, 72, &row);
    pump_layout();
    snap(
        dir,
        "01_query_bar_edit.png",
        row.upcast_ref::<gtk::Widget>(),
    );
}

#[test]
fn mock_visual_theme_capture() {
    let Some(cap_dir) =
        std::env::var_os("MOCK_VISUAL_CAPTURE_DIR").map(PathBuf::from)
    else {
        return;
    };
    crate::on_gtk_thread(move || {
        fs::create_dir_all(&cap_dir).unwrap();
        let _css = ScopedCss::load();
        let _bg_css = ScopedCss::load_str(CAPTURE_BG_CSS);
        crate::kit::install_default_icon_theme();

        let dir = TempHome::new("visual-theme-capture");
        let db = Rc::new(Db::with_samples().unwrap());
        let readme = db.items("name:README.md").unwrap()[0].clone();
        db.edit_noconfirm(
            &crate::domain::tags::id_query(&[readme.id]),
            Some("status:todo project:ui project:docs"),
            ttfm::edit::QueryType::Tag,
        )
        .unwrap();
        let mut app = App::new_for_test_with_titlebar(db.clone(), &dir);
        app.window.present();
        crate::pump_until(Duration::from_secs(2), || {
            app.window.is_mapped() && app.window.width() > 0
        });

        let query =
            "((size:>100 | status:^draft) & sum(size:)) | project: &: ext:";
        let fallback = "((size:>100 | status:^draft) & sum(size:))";
        let chosen = if crate::query_bar::validate(query).is_ok() {
            query
        } else if crate::query_bar::validate(fallback).is_ok() {
            fallback
        } else {
            "(status:todo | status:done) & project:selector"
        };
        let _ = app.handle(Msg::SetQuery(chosen.into()));

        let t_todo = parse_tag("status:todo").unwrap();
        let t_done = parse_tag("status:done").unwrap();
        let t_proj = parse_tag("project:selector").unwrap();
        let readme = db.items("name:README.md").unwrap()[0].clone();
        let items = db.items("*:*").unwrap();

        app.staged.record_temp(Staged::Tags(vec![t_todo.clone()]));
        app.staged.push_explicit(Staged::Tags(vec![t_proj.clone()]));
        app.staged
            .record_temp(Staged::Tags(vec![t_todo.clone(), t_done.clone()]));
        app.staged.record_temp(Staged::Types(vec![
            TagType::from("project"),
            TagType::from("ext"),
        ]));
        app.staged.push_explicit(Staged::Items(vec![
            crate::stage::StagedItem::from_item(&readme),
        ]));

        app.side.add_cut_types(vec![TagType::from("status")]);
        app.side.add_cut_types(vec![
            TagType::from("project"),
            TagType::from("ext"),
        ]);
        app.side.add_cut_operand("sum(size:)".into());
        app.refresh();
        pump_layout();

        let win_child = app.window.child().unwrap();
        snap(&cap_dir, "01_main_window.png", &win_child);
        snap(
            &cap_dir,
            "01_query_bar.png",
            app.bar.header.upcast_ref::<gtk::Widget>(),
        );

        dnd::set_active_drag(Some(Payload::Tag(
            t_todo.clone(),
            Origin::Library,
        )));
        pump_layout();
        snap(
            &cap_dir,
            "01_query_bar_drag.png",
            app.bar.header.upcast_ref::<gtk::Widget>(),
        );
        dnd::set_active_drag(None);
        pump_layout();

        capture_inline_edit_preview(&cap_dir);

        snap(
            &cap_dir,
            "02_right_pane.png",
            app.side.inspector.upcast_ref::<gtk::Widget>(),
        );
        snap(
            &cap_dir,
            "03_stage.png",
            app.stage.root.upcast_ref::<gtk::Widget>(),
        );

        // Open Focus Card on README.md with 2- and 3-label groups.
        let _ = app.handle(Msg::ClickItem {
            id: readme.id,
            ctrl: false,
            shift: false,
        });
        app.refresh();
        pump_layout();
        let _ = app.handle(Msg::FocusTagStepSelection(1));
        pump_layout();
        let shell = named(&app.list.root, "focus-card-shell");
        snap(&cap_dir, "04_focus_card.png", &shell);
        snap(&cap_dir, "04_focus_full.png", &win_child);

        // Build Decal dialog form in Tag mode and toggle to Type mode.
        let from_items = vec![readme.clone()];
        let main_rs = db
            .items("name:main.rs")
            .ok()
            .and_then(|v| v.into_iter().next())
            .unwrap_or_else(|| {
                items
                    .iter()
                    .find(|it| it.id != readme.id)
                    .cloned()
                    .expect("second item for decal capture")
            });
        let to_items = vec![main_rs];
        let to_ids: Vec<_> = to_items.iter().map(|i| i.id).collect();
        let entries = collect_decal_entries(&from_items, &to_ids);
        assert!(!entries.is_empty(), "Decal entries must not be empty");
        let from_side = build_decal_side(&from_items, |it, sz| {
            app.list.item_main_icon_widget(it, sz)
        });
        let to_side = build_decal_side(&to_items, |it, sz| {
            app.list.item_main_icon_widget(it, sz)
        });
        let form =
            build_decal_modal_form(&from_side, &to_side, &entries, &app.modal);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
        card.add_css_class("modal-card");
        card.append(&form.root);
        let _guard = crate::test_window(640, 520, &card);
        pump_layout();
        snap(&cap_dir, "05_decal_a.png", card.upcast_ref::<gtk::Widget>());
        let toggle = named(&form.root, "decal-mode-toggle")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        toggle.set_active(!toggle.is_active());
        pump_layout();
        snap(&cap_dir, "05_decal_b.png", card.upcast_ref::<gtk::Widget>());
    });
}
