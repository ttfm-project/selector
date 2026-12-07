use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::helpers::{collect, descendants, drain, named};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::tags::parse_tag;
use crate::ui::overlay::Panel;
use crate::ui::side::{Side, SideAddKind, SideTab, TagList};
use crate::ui::Ctx;

fn type_toggle_button(inspector: &gtk::Box) -> gtk::ToggleButton {
    named(inspector, "side-type-toggle")
        .downcast::<gtk::ToggleButton>()
        .expect("side-type-toggle must be ToggleButton")
}

fn finder_entries(inspector: &gtk::Box) -> gtk::Entry {
    let entries: Vec<gtk::Entry> = descendants(inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.has_css_class("finder-entry"))
        .filter_map(|w| w.downcast::<gtk::Entry>().ok())
        .collect();
    assert_eq!(entries.len(), 1);
    entries[0].clone()
}

fn tag_chips_matching(root: &gtk::Widget, text: &str) -> Vec<gtk::Widget> {
    descendants(root)
        .into_iter()
        .filter(|w| {
            (w.has_css_class("tag-chip")
                || w.has_css_class("tag-chip-forbidden"))
                && w.tooltip_text().as_deref() == Some(text)
        })
        .collect()
}

fn type_chips_matching(root: &gtk::Widget, prefix: &str) -> Vec<gtk::Label> {
    descendants(root)
        .into_iter()
        .filter(|w| w.has_css_class("tag-chip"))
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .filter(|l| l.label().starts_with(prefix))
        .collect()
}

#[test]
fn right_pane_unifies_selected_tags_and_types_with_dashed_frame() {
    crate::on_gtk_thread(run_unified_right_pane);
}

fn run_unified_right_pane() {
    let db = Db::shared_samples();
    let (tx, rx) = relm4::channel::<Msg>();
    let seen = Rc::new(RefCell::new(Vec::new()));
    glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let side = Side::new(&ctx);

    let type_toggle = type_toggle_button(&side.inspector);
    assert!(!type_toggle.is_active());
    assert_eq!(side.tab(), SideTab::Tags);

    let tags_frame = named(&side.inspector, "selected-tags-frame");
    assert!(tags_frame.has_css_class("selected-tags-frame"));

    side.show_inspector(0, Vec::new(), 1);
    assert!(!tags_frame.is_visible());

    let album = parse_tag("album:holiday").unwrap();
    let todo = parse_tag("status:todo").unwrap();
    let kind = parse_tag("item_kind:file").unwrap();
    let attached =
        vec![(album.clone(), 1), (todo.clone(), 1), (kind.clone(), 1)];
    side.show_inspector(1, attached.clone(), 1);
    assert_eq!(side.tab(), SideTab::Tags);
    assert!(tags_frame.is_visible());
    assert_eq!(tag_chips_matching(&tags_frame, "album:holiday").len(), 1);
    assert_eq!(tag_chips_matching(&tags_frame, "status:todo").len(), 1);
    assert_eq!(tag_chips_matching(&tags_frame, "item_kind:file").len(), 1);
    assert_eq!(
        tag_chips_matching(side.inspector.upcast_ref(), "status:todo").len(),
        1
    );
    assert!(tag_chips_matching(&tags_frame, "project:selector").is_empty());
    assert_eq!(
        tag_chips_matching(side.inspector.upcast_ref(), "project:selector")
            .len(),
        1
    );

    let finder_entry = finder_entries(&side.inspector);
    let add_attach = named(&tags_frame, "side-add-attach")
        .downcast::<gtk::Button>()
        .unwrap();
    let add_tag = named(&side.inspector, "side-add-tag")
        .downcast::<gtk::Button>()
        .unwrap();
    assert!(!add_tag.is_ancestor(&tags_frame));

    finder_entry.set_text("project:brandnew");
    side.show_inspector(1, attached.clone(), 1);
    assert!(add_attach.is_visible());
    assert!(add_tag.is_visible());
    assert_eq!(add_attach.label().as_deref(), Some("+ (project:brandnew)"));
    assert_eq!(add_tag.label().as_deref(), Some("+ (project:brandnew)"));
    drain(&seen);
    add_attach.emit_clicked();
    add_tag.emit_clicked();
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::SideAdd(SideAddKind::Attach, t) if t == "project:brandnew"
    )));
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::SideAdd(SideAddKind::CreateTag, t) if t == "project:brandnew"
    )));

    finder_entry.set_text("project:selector");
    side.show_inspector(1, attached.clone(), 1);
    assert!(add_attach.is_visible());
    assert!(!add_tag.is_visible());

    finder_entry.set_text("");
    type_toggle.set_active(true);
    side.show_inspector(1, attached.clone(), 1);
    assert_eq!(side.tab(), SideTab::Types);
    assert!(tags_frame.is_visible());
    assert_eq!(type_chips_matching(&tags_frame, "album:").len(), 1);
    assert_eq!(type_chips_matching(&tags_frame, "status:").len(), 1);
    assert_eq!(type_chips_matching(&tags_frame, "item_kind:").len(), 1);
    assert_eq!(
        type_chips_matching(side.inspector.upcast_ref(), "album:").len(),
        1
    );
    assert_eq!(
        type_chips_matching(side.inspector.upcast_ref(), "status:").len(),
        1
    );
    assert_eq!(
        type_chips_matching(side.inspector.upcast_ref(), "item_kind:").len(),
        1
    );
    assert!(type_chips_matching(&tags_frame, "project:").is_empty());
    assert_eq!(
        type_chips_matching(side.inspector.upcast_ref(), "project:").len(),
        1
    );

    let add_type = named(&side.inspector, "side-add-type")
        .downcast::<gtk::Button>()
        .unwrap();
    assert!(!add_type.is_ancestor(&tags_frame));
    finder_entry.set_text("brandnewtype");
    side.show_inspector(1, attached, 1);
    assert!(add_type.is_visible());
    assert_eq!(add_type.label().as_deref(), Some("+ (brandnewtype)"));
    drain(&seen);
    add_type.emit_clicked();
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::SideAdd(SideAddKind::CreateType, t) if t == "brandnewtype"
    )));
    finder_entry.set_text("");

    side.show_inspector(0, Vec::new(), 1);
    assert_eq!(side.tab(), SideTab::Types);
    assert!(!tags_frame.is_visible());
    assert_eq!(
        type_chips_matching(side.inspector.upcast_ref(), "item_kind:").len(),
        1
    );
    side.load_more(TagList::User);
    side.load_more(TagList::System);
    assert_eq!(
        type_chips_matching(side.inspector.upcast_ref(), "album:").len(),
        1
    );
    assert_eq!(
        type_chips_matching(side.inspector.upcast_ref(), "status:").len(),
        1
    );

    type_toggle.set_active(false);
    side.show_inspector(0, Vec::new(), 1);
    assert_eq!(side.tab(), SideTab::Tags);
    assert_eq!(
        tag_chips_matching(side.inspector.upcast_ref(), "status:todo").len(),
        1
    );
}
