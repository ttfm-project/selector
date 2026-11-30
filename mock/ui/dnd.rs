use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use super::Tx;
use crate::app::Msg;
use crate::model::stage::StageId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Block(usize),
    Staged(StageId),
    Inspector,
    Library,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Items(Vec<ItemId>),
    StagedItems(StageId, Vec<ItemId>),
    Tag(TypedTag, Origin),
    Tags(Vec<TypedTag>, Origin),
    Type(TagType, Origin),
    Types(Vec<TagType>, Origin),
    Query(String),
    Operand(String),
    Favorite(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Zone {
    Stage,
    Trash,
    Home,
    Pinned(Option<usize>),
    Favorites,
    Side,
    SideSelected,
    Query,
    Center,
    Item(ItemId),
    Chip(TypedTag, Origin),
}

#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "SelectorPayload")]
struct Dragged(Payload);

pub fn files(paths: &[PathBuf]) -> gdk::ContentProvider {
    let files: Vec<gio::File> = paths.iter().map(gio::File::for_path).collect();
    let text: Vec<String> =
        paths.iter().map(|p| p.display().to_string()).collect();
    gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(
            &gdk::FileList::from_array(&files).to_value(),
        ),
        gdk::ContentProvider::for_value(&text.join("\n").to_value()),
    ])
}

pub fn provider(payload: Payload, paths: &[PathBuf]) -> gdk::ContentProvider {
    let value = gdk::ContentProvider::for_value(&Dragged(payload).to_value());
    if paths.is_empty() {
        return value;
    }
    gdk::ContentProvider::new_union(&[value, files(paths)])
}

fn has_drag_source(widget: &gtk::Widget) -> bool {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items()).any(|index| {
        controllers
            .item(index)
            .and_downcast::<gtk::DragSource>()
            .is_some()
    })
}

// Sources capture the press before their children see it, so an outer source
// must stand down when the press lands on a nested source.
fn starts_on_nested_source(source: &gtk::DragSource, x: f64, y: f64) -> bool {
    let Some(outer) = source.widget() else {
        return false;
    };
    let mut hit = outer.pick(x, y, gtk::PickFlags::DEFAULT);
    while let Some(widget) = hit.filter(|widget| *widget != outer) {
        if has_drag_source(&widget) {
            return true;
        }
        hit = widget.parent();
    }
    false
}

pub type DragData = (String, gdk::ContentProvider);

pub fn is_internal_drag(drop: Option<&gdk::Drop>) -> bool {
    let payload = Dragged::static_type();
    drop.is_some_and(|drop| drop.formats().contains_type(payload))
}

pub fn drag_source_at<F>(widget: &impl IsA<gtk::Widget>, prepare: F)
where
    F: Fn(&gtk::DragSource, f64, f64) -> Option<DragData> + 'static,
{
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::COPY);
    source.set_propagation_phase(gtk::PropagationPhase::Capture);
    let label = Rc::new(RefCell::new(String::new()));
    let prepared = label.clone();
    source.connect_prepare(move |source, x, y| {
        if starts_on_nested_source(source, x, y) {
            return None;
        }
        let (text, provider) = prepare(source, x, y)?;
        *prepared.borrow_mut() = text;
        Some(provider)
    });
    source.connect_drag_begin(move |_, drag| {
        let badge = gtk::Label::new(Some(&label.borrow()));
        badge.add_css_class("drag-badge");
        gtk::DragIcon::for_drag(drag).set_child(Some(&badge));
    });
    widget.add_controller(source);
}

pub fn drag_source(
    widget: &impl IsA<gtk::Widget>,
    prepare: impl Fn(&gtk::DragSource) -> Option<(String, gdk::ContentProvider)>
        + 'static,
) {
    drag_source_at(widget, move |source, _, _| prepare(source));
}

pub fn chip_source(
    widget: &impl IsA<gtk::Widget>,
    payload: Payload,
    label: &str,
) {
    let label = label.to_string();
    drag_source(widget, move |_| {
        Some((label.clone(), provider(payload.clone(), &[])))
    });
}

fn hooked_drag_source(
    widget: &impl IsA<gtk::Widget>,
    payload: Payload,
    label: &str,
    on_begin: impl Fn() + 'static,
    on_end: impl Fn() + 'static,
) {
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::COPY);
    source.set_propagation_phase(gtk::PropagationPhase::Capture);
    let badge_text = label.to_string();
    source.connect_prepare(move |_, _, _| Some(provider(payload.clone(), &[])));
    source.connect_drag_begin(move |_, drag| {
        let badge = gtk::Label::new(Some(&badge_text));
        badge.add_css_class("drag-badge");
        gtk::DragIcon::for_drag(drag).set_child(Some(&badge));
        on_begin();
    });
    source.connect_drag_end(move |_, _, _| on_end());
    widget.add_controller(source);
}

pub fn stage_drag_source(
    widget: &impl IsA<gtk::Widget>,
    payload: Payload,
    label: &str,
    on_begin: impl Fn() + 'static,
    on_end: impl Fn() + 'static,
) {
    hooked_drag_source(widget, payload, label, on_begin, on_end);
}

pub fn drop_target(
    widget: &impl IsA<gtk::Widget>,
    tx: &Tx,
    zone: impl Fn() -> Zone + 'static,
) {
    let target =
        gtk::DropTarget::new(Dragged::static_type(), gdk::DragAction::COPY);
    let tx = tx.clone();
    target.connect_drop(move |_, value, _, _| {
        let dragged = value
            .get::<Dragged>()
            .expect("the drop target only accepts this type");
        tx.emit(Msg::Dropped(dragged.0, zone()));
        true
    });
    widget.add_controller(target);
}

pub fn file_target(widget: &impl IsA<gtk::Widget>, tx: &Tx) {
    let file_list = gdk::FileList::static_type();
    let target = gtk::DropTarget::new(file_list, gdk::DragAction::COPY);
    target.connect_accept(move |_, drop| {
        drop.drag().is_none() && drop.formats().contains_type(file_list)
    });
    let tx = tx.clone();
    target.connect_drop(move |_, value, _, _| {
        let list = value
            .get::<gdk::FileList>()
            .expect("the drop target only accepts this type");
        let paths = list.files().iter().filter_map(|f| f.path()).collect();
        tx.emit(Msg::FilesDropped(paths));
        true
    });
    widget.add_controller(target);
}
