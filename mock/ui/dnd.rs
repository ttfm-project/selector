use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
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
use crate::model::query::QueryFunc;
use crate::model::stage::StageId;
use crate::model::tags::{
    can_delete_library_tag, can_delete_library_type, can_untag, is_editable,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Block(usize),
    Staged(StageId),
    CutType(u64),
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
    #[cfg_attr(not(test), allow(dead_code))]
    Operand(String),
    CutOperand(String, u64),
    Func(QueryFunc),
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
    SideTypeTab,
    SideFuncButton(QueryFunc),
    SideFinder,
    Query,
    QueryBlock(usize),
    Center,
    Item(ItemId),
    Chip(TypedTag, Origin),
}

#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "SelectorPayload")]
struct Dragged(Payload);

type DragListener = Box<dyn Fn(Option<&Payload>) -> bool>;

thread_local! {
    static ACTIVE_DRAG: RefCell<Option<Payload>> = const { RefCell::new(None) };
    static ACTIVE_BADGE: RefCell<Option<(gtk::Label, String)>> =
        const { RefCell::new(None) };
    static DRAG_LISTENERS: RefCell<Vec<DragListener>> =
        const { RefCell::new(Vec::new()) };
    static FOCUS_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static DRAG_BLOCKED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn on_active_drag_changed(
    listener: impl Fn(Option<&Payload>) -> bool + 'static,
) {
    DRAG_LISTENERS.with(|slot| slot.borrow_mut().push(Box::new(listener)));
}

pub(crate) fn set_active_badge(badge: Option<(gtk::Label, String)>) {
    ACTIVE_BADGE.with(|slot| *slot.borrow_mut() = badge);
}

pub(crate) fn preview_active_badge(override_text: Option<&str>) {
    ACTIVE_BADGE.with(|slot| {
        if let Some((label, original)) = slot.borrow().as_ref() {
            let next = override_text.unwrap_or(original);
            label.set_label(next);
        }
    });
}

pub(crate) fn extract_cut_types(payload: &Payload) -> Option<Vec<TagType>> {
    match payload {
        Payload::Tag(tag, _) => Some(vec![tag.tag_type()]),
        Payload::Tags(tags, _) => {
            let mut types = Vec::new();
            for tag in tags {
                let kind = tag.tag_type();
                if !types.contains(&kind) {
                    types.push(kind);
                }
            }
            (!types.is_empty()).then_some(types)
        }
        _ => None,
    }
}

pub(crate) fn type_tab_preview_text(payload: &Payload) -> Option<String> {
    let types = extract_cut_types(payload)?;
    match types.as_slice() {
        [only] => Some(format!("{only}:")),
        [first, rest @ ..] => Some(format!("{first}: (+{})", rest.len())),
        [] => None,
    }
}

pub(crate) fn preview_type_tab_hover(entering: bool) {
    if !entering {
        preview_active_badge(None);
        return;
    }
    let preview = active_drag().as_ref().and_then(type_tab_preview_text);
    preview_active_badge(preview.as_deref());
}

pub(crate) fn set_active_drag(payload: Option<Payload>) {
    if payload.is_none() {
        set_active_badge(None);
    }
    ACTIVE_DRAG.with(|slot| *slot.borrow_mut() = payload.clone());
    let mut listeners =
        DRAG_LISTENERS.with(|slot| std::mem::take(&mut *slot.borrow_mut()));
    listeners.retain(|cb| cb(payload.as_ref()));
    DRAG_LISTENERS.with(|slot| {
        let mut current = slot.borrow_mut();
        listeners.append(&mut current);
        *current = listeners;
    });
}

pub(crate) fn active_drag() -> Option<Payload> {
    ACTIVE_DRAG.with(|slot| slot.borrow().clone())
}

pub(crate) fn set_focus_active(focused: bool) {
    FOCUS_ACTIVE.with(|slot| slot.set(focused));
}

pub(crate) fn is_focus_active() -> bool {
    FOCUS_ACTIVE.with(Cell::get)
}

pub(crate) fn set_drag_blocked(blocked: bool) {
    DRAG_BLOCKED.with(|slot| slot.set(blocked));
}

pub(crate) fn is_drag_blocked() -> bool {
    DRAG_BLOCKED.with(Cell::get)
}

fn tags_editable(tags: &[TypedTag]) -> bool {
    !tags.is_empty() && tags.iter().all(|tag| is_editable(&tag.tag_type()))
}

fn tags_untaggable(tags: &[TypedTag]) -> bool {
    !tags.is_empty() && tags.iter().all(|tag| can_untag(&tag.tag_type()))
}

pub fn can_accept_drop(payload: &Payload, zone: &Zone, focused: bool) -> bool {
    match zone {
        Zone::Chip(tag, _) => {
            matches!(payload, Payload::Items(_) | Payload::StagedItems(_, _))
                && is_editable(&tag.tag_type())
        }
        Zone::SideSelected => {
            focused
                && match payload {
                    Payload::Tag(t, o) if *o != Origin::Inspector => {
                        is_editable(&t.tag_type())
                    }
                    Payload::Tags(ts, o) if *o != Origin::Inspector => {
                        tags_editable(ts)
                    }
                    _ => false,
                }
        }
        Zone::Side => {
            focused
                && match payload {
                    Payload::Tag(t, Origin::Inspector) => {
                        can_untag(&t.tag_type())
                    }
                    Payload::Tags(ts, Origin::Inspector) => tags_untaggable(ts),
                    _ => false,
                }
        }
        Zone::SideTypeTab => extract_cut_types(payload).is_some(),
        Zone::SideFuncButton(func) => {
            *func != QueryFunc::Id
                && matches!(
                    payload,
                    Payload::Tag(..)
                        | Payload::Tags(..)
                        | Payload::Type(..)
                        | Payload::Types(..)
                )
        }
        Zone::SideFinder => {
            matches!(payload, Payload::Tag(..) | Payload::Type(..))
        }
        Zone::Trash => match payload {
            Payload::Items(_)
            | Payload::StagedItems(_, _)
            | Payload::Tag(_, Origin::Staged(_) | Origin::Block(_))
            | Payload::Tags(_, Origin::Staged(_))
            | Payload::Type(
                _,
                Origin::Staged(_) | Origin::Block(_) | Origin::CutType(_),
            )
            | Payload::Types(_, Origin::Staged(_) | Origin::CutType(_))
            | Payload::CutOperand(_, _) => true,
            Payload::Tag(t, Origin::Library) => can_delete_library_tag(t),
            Payload::Tags(ts, Origin::Library) => {
                !ts.is_empty() && ts.iter().all(can_delete_library_tag)
            }
            Payload::Type(ty, Origin::Library) => can_delete_library_type(ty),
            Payload::Types(tys, Origin::Library) => {
                !tys.is_empty() && tys.iter().all(can_delete_library_type)
            }
            Payload::Tag(t, Origin::Inspector) => {
                focused && can_untag(&t.tag_type())
            }
            Payload::Tags(ts, Origin::Inspector) => {
                focused && tags_untaggable(ts)
            }
            _ => false,
        },
        Zone::Center | Zone::Item(_) => match payload {
            Payload::Items(_)
            | Payload::StagedItems(_, _)
            | Payload::Query(_)
            | Payload::Favorite(_) => true,
            Payload::Tag(t, _) => is_editable(&t.tag_type()),
            Payload::Tags(ts, _) => tags_editable(ts),
            Payload::Type(..)
            | Payload::Types(..)
            | Payload::Operand(_)
            | Payload::CutOperand(_, _)
            | Payload::Func(_) => false,
        },
        Zone::Stage => matches!(
            payload,
            Payload::Items(_)
                | Payload::StagedItems(_, _)
                | Payload::Tag(..)
                | Payload::Tags(..)
                | Payload::Type(..)
                | Payload::Types(..)
        ),
        Zone::Query => !focused && !matches!(payload, Payload::Func(_)),
        Zone::QueryBlock(_) => {
            !focused
                && matches!(payload, Payload::Func(f) if *f != QueryFunc::Id)
        }
        Zone::Home | Zone::Pinned(_) | Zone::Favorites => {
            !matches!(payload, Payload::Func(_))
        }
    }
}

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

pub fn image_provider(
    payload: Payload,
    path: &Path,
    texture: &gdk::Texture,
) -> gdk::ContentProvider {
    let dragged = gdk::ContentProvider::for_value(&Dragged(payload).to_value());
    let img = gdk::ContentProvider::for_value(&texture.to_value());
    gdk::ContentProvider::new_union(&[
        dragged,
        img,
        files(&[path.to_path_buf()]),
    ])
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
    let dragged = Rc::new(RefCell::new(None::<Payload>));
    let (prepared_lbl, prepared_pay) = (label.clone(), dragged.clone());
    source.connect_prepare(move |source, x, y| {
        if is_drag_blocked() || starts_on_nested_source(source, x, y) {
            return None;
        }
        let (text, provider) = prepare(source, x, y)?;
        let payload = provider
            .value(Dragged::static_type())
            .ok()
            .and_then(|val| val.get::<Dragged>().ok())
            .map(|wrapped| wrapped.0);
        *prepared_lbl.borrow_mut() = text;
        *prepared_pay.borrow_mut() = payload;
        Some(provider)
    });
    let (begin_lbl, begin_pay) = (label, dragged);
    source.connect_drag_begin(move |_, drag| {
        let text = begin_lbl.borrow().clone();
        let badge = gtk::Label::new(Some(&text));
        badge.add_css_class("drag-badge");
        gtk::DragIcon::for_drag(drag).set_child(Some(&badge));
        set_active_badge(Some((badge, text)));
        set_active_drag(begin_pay.borrow().clone());
    });
    source.connect_drag_end(move |_, _, _| set_active_drag(None));
    source.connect_drag_cancel(move |_, _, _| {
        set_active_drag(None);
        false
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
    let prep_payload = payload.clone();
    source.connect_prepare(move |_, _, _| {
        if is_drag_blocked() {
            return None;
        }
        Some(provider(prep_payload.clone(), &[]))
    });
    source.connect_drag_begin(move |_, drag| {
        let badge = gtk::Label::new(Some(&badge_text));
        badge.add_css_class("drag-badge");
        gtk::DragIcon::for_drag(drag).set_child(Some(&badge));
        set_active_badge(Some((badge, badge_text.clone())));
        set_active_drag(Some(payload.clone()));
        on_begin();
    });
    source.connect_drag_end(move |_, _, _| {
        set_active_drag(None);
        on_end();
    });
    source.connect_drag_cancel(move |_, _, _| {
        set_active_drag(None);
        false
    });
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
    let zone = Rc::new(zone);
    let accept_zone = zone.clone();
    target.connect_accept(move |_, drop| {
        if is_drag_blocked()
            || !drop.formats().contains_type(Dragged::static_type())
        {
            return false;
        }
        let Some(payload) = active_drag() else {
            return true;
        };
        can_accept_drop(&payload, &accept_zone(), is_focus_active())
    });
    let enter_zone = zone.clone();
    target.connect_enter(move |_, _, _| {
        if is_drag_blocked() {
            return gdk::DragAction::empty();
        }
        let current = enter_zone();
        if current == Zone::SideTypeTab {
            preview_type_tab_hover(true);
        }
        let Some(payload) = active_drag() else {
            return gdk::DragAction::COPY;
        };
        if can_accept_drop(&payload, &current, is_focus_active()) {
            gdk::DragAction::COPY
        } else {
            gdk::DragAction::empty()
        }
    });
    let leave_zone = zone.clone();
    target.connect_leave(move |_| {
        if leave_zone() == Zone::SideTypeTab {
            preview_type_tab_hover(false);
        }
    });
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
        !is_drag_blocked()
            && drop.drag().is_none()
            && drop.formats().contains_type(file_list)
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

#[cfg(test)]
mod tests {
    use ttfm::types::ItemId;
    use ttfm::TagType;

    use super::{
        active_drag, can_accept_drop, extract_cut_types, is_drag_blocked,
        is_focus_active, set_active_drag, set_drag_blocked, set_focus_active,
        type_tab_preview_text, Origin, Payload, Zone,
    };
    use crate::model::query::QueryFunc;
    use crate::model::tags::parse_tag;

    #[test]
    fn can_accept_drop_enforces_zone_payload_and_focus_rules() {
        let proj = parse_tag("project:selector").unwrap();
        let rank = parse_tag("rank:0").unwrap();
        let path = parse_tag("path:/tmp/x").unwrap();
        let item_id = parse_tag("item_id:1").unwrap();
        let size = parse_tag("size:10").unwrap();

        let items = Payload::Items(vec![ItemId::Stored(1)]);
        let staged_items = Payload::StagedItems(1, vec![ItemId::Stored(1)]);
        let lib_proj = Payload::Tag(proj.clone(), Origin::Library);
        let staged_proj = Payload::Tag(proj.clone(), Origin::Staged(1));
        let ins_proj = Payload::Tag(proj.clone(), Origin::Inspector);
        let ins_rank = Payload::Tag(rank, Origin::Inspector);
        let ins_path = Payload::Tag(path, Origin::Inspector);
        let ins_id = Payload::Tag(item_id.clone(), Origin::Inspector);
        let lib_size = Payload::Tag(size.clone(), Origin::Library);
        let lib_many_bad =
            Payload::Tags(vec![proj.clone(), size.clone()], Origin::Library);
        let ins_many_bad =
            Payload::Tags(vec![proj.clone(), item_id], Origin::Inspector);
        let block_tag = Payload::Tag(proj.clone(), Origin::Block(0));
        let staged_type =
            Payload::Type(TagType::from("status"), Origin::Staged(2));
        let query = Payload::Query("status:todo".into());
        let operand = Payload::Operand("tag:*".into());
        let fav = Payload::Favorite(0);

        let chip_edit = Zone::Chip(proj.clone(), Origin::Library);
        let chip_ro = Zone::Chip(size, Origin::Inspector);
        assert!(can_accept_drop(&items, &chip_edit, true));
        assert!(can_accept_drop(&staged_items, &chip_edit, false));
        assert!(!can_accept_drop(&lib_proj, &chip_edit, true));
        assert!(!can_accept_drop(&items, &chip_ro, true));

        assert!(can_accept_drop(&lib_proj, &Zone::SideSelected, true));
        assert!(can_accept_drop(&staged_proj, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_proj, &Zone::SideSelected, false));
        assert!(!can_accept_drop(&ins_proj, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_size, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_many_bad, &Zone::SideSelected, true));

        assert!(can_accept_drop(&ins_proj, &Zone::Side, true));
        assert!(can_accept_drop(&ins_rank, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_proj, &Zone::Side, false));
        assert!(!can_accept_drop(&ins_path, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_id, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_many_bad, &Zone::Side, true));
        assert!(!can_accept_drop(&lib_proj, &Zone::Side, true));

        assert!(can_accept_drop(&items, &Zone::Trash, false));
        assert!(can_accept_drop(&staged_type, &Zone::Trash, false));
        assert!(can_accept_drop(&block_tag, &Zone::Trash, false));
        assert!(can_accept_drop(&ins_proj, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_proj, &Zone::Trash, false));
        assert!(!can_accept_drop(&ins_path, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_id, &Zone::Trash, true));
        assert!(can_accept_drop(&lib_proj, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_size, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_many_bad, &Zone::Trash, false));
        assert!(!can_accept_drop(&query, &Zone::Trash, false));
        assert!(!can_accept_drop(&fav, &Zone::Trash, false));

        assert!(can_accept_drop(&items, &Zone::Center, false));
        assert!(can_accept_drop(
            &query,
            &Zone::Item(ItemId::Stored(1)),
            false
        ));
        assert!(can_accept_drop(&lib_proj, &Zone::Center, false));
        assert!(!can_accept_drop(&staged_type, &Zone::Center, false));
        assert!(!can_accept_drop(&operand, &Zone::Center, false));
        assert!(!can_accept_drop(&lib_size, &Zone::Center, false));
        assert!(!can_accept_drop(&lib_many_bad, &Zone::Center, false));

        assert!(can_accept_drop(&items, &Zone::Stage, false));
        assert!(can_accept_drop(&lib_proj, &Zone::Stage, false));
        assert!(can_accept_drop(&staged_type, &Zone::Stage, false));
        assert!(!can_accept_drop(&query, &Zone::Stage, false));
        assert!(!can_accept_drop(&operand, &Zone::Stage, false));
        assert!(!can_accept_drop(&fav, &Zone::Stage, false));

        assert!(can_accept_drop(&lib_proj, &Zone::Query, false));
        assert!(!can_accept_drop(&lib_proj, &Zone::Query, true));
        assert!(can_accept_drop(&lib_proj, &Zone::Home, true));
        assert!(can_accept_drop(&query, &Zone::Pinned(None), true));
        assert!(can_accept_drop(&fav, &Zone::Favorites, true));

        let todo = parse_tag("status:todo").unwrap();
        let done = parse_tag("status:done").unwrap();
        let lib_many_ok =
            Payload::Tags(vec![proj.clone(), todo.clone()], Origin::Library);
        let same_type_many = Payload::Tags(vec![todo, done], Origin::Library);
        let empty_tags = Payload::Tags(Vec::new(), Origin::Library);
        let lib_type = Payload::Type(TagType::from("status"), Origin::Library);
        let cut_type =
            Payload::Type(TagType::from("status"), Origin::CutType(1));
        let many_types = Payload::Types(
            vec![TagType::from("status"), TagType::from("project")],
            Origin::Library,
        );
        let cut_types = Payload::Types(
            vec![TagType::from("status"), TagType::from("project")],
            Origin::CutType(2),
        );
        let lib_rank =
            Payload::Tag(parse_tag("rank:0").unwrap(), Origin::Library);
        let lib_name =
            Payload::Tag(parse_tag("name:foo").unwrap(), Origin::Library);
        let lib_wild =
            Payload::Tag(parse_tag("tag:*").unwrap(), Origin::Library);
        let sys_type_size =
            Payload::Type(TagType::from("size"), Origin::Library);
        let sys_type_name =
            Payload::Type(TagType::from("name"), Origin::Library);
        let sys_type_rank =
            Payload::Type(TagType::from("rank"), Origin::Library);
        let empty_types = Payload::Types(Vec::new(), Origin::Library);

        assert!(can_accept_drop(&cut_type, &Zone::Trash, false));
        assert!(can_accept_drop(&cut_types, &Zone::Trash, false));
        assert!(can_accept_drop(&lib_many_ok, &Zone::Trash, false));
        assert!(can_accept_drop(&lib_type, &Zone::Trash, false));
        assert!(can_accept_drop(&many_types, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_rank, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_name, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_wild, &Zone::Trash, false));
        assert!(!can_accept_drop(&empty_tags, &Zone::Trash, false));
        assert!(!can_accept_drop(&sys_type_size, &Zone::Trash, false));
        assert!(!can_accept_drop(&sys_type_name, &Zone::Trash, false));
        assert!(!can_accept_drop(&sys_type_rank, &Zone::Trash, false));
        assert!(!can_accept_drop(&empty_types, &Zone::Trash, false));

        assert!(can_accept_drop(&lib_proj, &Zone::SideTypeTab, false));
        assert!(can_accept_drop(&ins_proj, &Zone::SideTypeTab, true));
        assert!(can_accept_drop(&lib_many_ok, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&empty_tags, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&lib_type, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&items, &Zone::SideTypeTab, false));

        assert!(can_accept_drop(&lib_proj, &Zone::SideFinder, false));
        assert!(can_accept_drop(&ins_proj, &Zone::SideFinder, true));
        assert!(can_accept_drop(&lib_type, &Zone::SideFinder, false));
        assert!(can_accept_drop(&staged_type, &Zone::SideFinder, true));
        assert!(!can_accept_drop(&lib_many_ok, &Zone::SideFinder, false));
        assert!(!can_accept_drop(&many_types, &Zone::SideFinder, false));
        assert!(!can_accept_drop(&items, &Zone::SideFinder, false));

        assert_eq!(
            extract_cut_types(&lib_proj),
            Some(vec![TagType::from("project")])
        );
        assert_eq!(
            extract_cut_types(&lib_many_ok),
            Some(vec![TagType::from("project"), TagType::from("status")])
        );
        assert_eq!(
            extract_cut_types(&same_type_many),
            Some(vec![TagType::from("status")])
        );
        assert_eq!(extract_cut_types(&empty_tags), None);

        assert_eq!(
            type_tab_preview_text(&lib_proj).as_deref(),
            Some("project:")
        );
        assert_eq!(
            type_tab_preview_text(&lib_many_ok).as_deref(),
            Some("project: (+1)")
        );
        assert_eq!(
            type_tab_preview_text(&same_type_many).as_deref(),
            Some("status:")
        );
        assert_eq!(type_tab_preview_text(&empty_tags), None);
        assert_eq!(type_tab_preview_text(&lib_type), None);
        assert_eq!(type_tab_preview_text(&items), None);

        set_active_drag(Some(lib_proj.clone()));
        assert_eq!(active_drag().as_ref(), Some(&lib_proj));
        set_active_drag(None);
        assert!(active_drag().is_none());

        set_focus_active(true);
        assert!(is_focus_active());
        set_focus_active(false);
        assert!(!is_focus_active());

        set_drag_blocked(true);
        assert!(is_drag_blocked());
        set_drag_blocked(false);
        assert!(!is_drag_blocked());

        let fn_sum = Payload::Func(QueryFunc::Sum);
        let fn_id = Payload::Func(QueryFunc::Id);
        let cut_op = Payload::CutOperand("sum(size:)".into(), 9);
        assert!(can_accept_drop(&fn_sum, &Zone::QueryBlock(0), false));
        assert!(!can_accept_drop(&fn_sum, &Zone::QueryBlock(0), true));
        assert!(!can_accept_drop(&fn_id, &Zone::QueryBlock(0), false));
        assert!(!can_accept_drop(&lib_proj, &Zone::QueryBlock(0), false));
        assert!(!can_accept_drop(&fn_sum, &Zone::Query, false));
        assert!(!can_accept_drop(
            &lib_proj,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(!can_accept_drop(
            &lib_type,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(!can_accept_drop(
            &lib_many_ok,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(!can_accept_drop(
            &many_types,
            &Zone::SideFuncButton(QueryFunc::Id),
            false
        ));
        assert!(can_accept_drop(
            &lib_proj,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(
            &lib_type,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(
            &lib_many_ok,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(
            &many_types,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(!can_accept_drop(
            &items,
            &Zone::SideFuncButton(QueryFunc::Count),
            false
        ));
        assert!(can_accept_drop(&cut_op, &Zone::Trash, false));
        assert!(can_accept_drop(&cut_op, &Zone::Query, false));
    }

    #[test]
    fn image_provider_exposes_payload_texture_and_file_list() {
        crate::on_gtk_thread(|| {
            use relm4::gtk::gdk;
            use relm4::gtk::prelude::*;
            use std::fs;
            use ttfm::types::ItemId;

            let dir = crate::test_support::TempHome::new("dnd-image-provider");
            let path = dir.join("dot.png");
            let mut png = Vec::new();
            let tex = gdk::MemoryTexture::new(
                1,
                1,
                gdk::MemoryFormat::R8g8b8a8,
                &relm4::gtk::glib::Bytes::from_static(&[255, 0, 0, 255]),
                4,
            );
            let bytes = tex.save_to_png_bytes();
            png.extend_from_slice(&bytes);
            fs::write(&path, &png).unwrap();

            let loaded = gdk::Texture::from_file(
                &relm4::gtk::gio::File::for_path(&path),
            )
            .unwrap();
            let cp = super::image_provider(
                Payload::Items(vec![ItemId::Stored(1)]),
                &path,
                &loaded,
            );
            let formats = cp.formats();
            assert!(formats.contains_type(super::Dragged::static_type()));
            assert!(formats.contains_type(gdk::Texture::static_type()));
            assert!(formats.contains_type(gdk::FileList::static_type()));
        });
    }
}
