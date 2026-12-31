use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::tag_shape::{TagShape, TagShapeKind};
use super::{clear, style, Tx};
use crate::app::Msg;
#[cfg(test)]
#[allow(unused_imports)]
pub use crate::domain::dnd::type_tab_preview_text;
pub use crate::domain::dnd::{
    can_accept_drop, extract_cut_types, Origin, Payload, Zone,
};
use crate::domain::tags::format_tag_label;

#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "SelectorPayload")]
struct Dragged(Payload);

type DragListener = Box<dyn Fn(Option<&Payload>) -> bool>;

struct ActiveBadge {
    host: gtk::Box,
    original: gtk::Widget,
    fallback: Option<(gtk::Label, String)>,
}

thread_local! {
    static ACTIVE_DRAG: RefCell<Option<Payload>> = const { RefCell::new(None) };
    static ACTIVE_BADGE: RefCell<Option<ActiveBadge>> =
        const { RefCell::new(None) };
    static DRAG_LISTENERS: RefCell<Vec<DragListener>> =
        const { RefCell::new(Vec::new()) };
    static FOCUS_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static DRAG_BLOCKED: Cell<bool> = const { Cell::new(false) };
}

fn build_drag_icon_widget(
    payload: Option<&Payload>,
    fallback_text: &str,
) -> (gtk::Widget, Option<(gtk::Label, String)>) {
    let pal = style::tag_palette();
    let lv4 = pal.selected_lv4();
    match payload {
        Some(Payload::Tag(tag, _)) => {
            let sh = TagShape::tag_text(
                26.0,
                tag.tag_type().as_str(),
                &format_tag_label(tag),
                lv4,
            );
            sh.add_css_class("tag-shape-md");
            (sh.upcast(), None)
        }
        Some(Payload::Tags(tags, _)) if !tags.is_empty() => {
            let first = &tags[0];
            let sh = TagShape::new(TagShapeKind::Tag, 26.0);
            sh.add_css_class("tag-shape-md");
            sh.set_style(lv4);
            let ty = gtk::Label::new(Some(first.tag_type().as_str()));
            ty.add_css_class("tag-shape-type");
            sh.set_type_child(Some(&ty));
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.set_valign(gtk::Align::Center);
            let lbl = gtk::Label::new(Some(&format_tag_label(first)));
            lbl.add_css_class("tag-shape-label");
            row.append(&lbl);
            if tags.len() > 1 {
                let sfx =
                    gtk::Label::new(Some(&format!(" (+{})", tags.len() - 1)));
                sfx.add_css_class("tag-shape-suffix");
                row.append(&sfx);
                sh.set_stack_layers(3);
            }
            sh.set_label_child(Some(&row));
            (sh.upcast(), None)
        }
        Some(Payload::Type(ty, _)) => {
            let sh = TagShape::type_text(26.0, ty.as_str(), lv4);
            sh.add_css_class("tag-shape-md");
            (sh.upcast(), None)
        }
        Some(Payload::Types(tys, _)) if !tys.is_empty() => {
            let sh = TagShape::new(TagShapeKind::Type, 26.0);
            sh.add_css_class("tag-shape-md");
            sh.set_style(lv4);
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.set_valign(gtk::Align::Center);
            let lbl = gtk::Label::new(Some(tys[0].as_str()));
            lbl.add_css_class("tag-shape-type");
            row.append(&lbl);
            if tys.len() > 1 {
                let sfx =
                    gtk::Label::new(Some(&format!(" (+{})", tys.len() - 1)));
                sfx.add_css_class("tag-shape-suffix");
                row.append(&sfx);
                sh.set_stack_layers(3);
            }
            sh.set_single_child(Some(&row));
            (sh.upcast(), None)
        }
        _ => {
            let badge = gtk::Label::new(Some(fallback_text));
            badge.add_css_class("drag-badge");
            (
                badge.clone().upcast(),
                Some((badge, fallback_text.to_string())),
            )
        }
    }
}

fn attach_drag_badge(drag: &gdk::Drag, payload: Option<&Payload>, text: &str) {
    let host = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    host.add_css_class("drag-badge-shape");
    let (original, fallback) = build_drag_icon_widget(payload, text);
    host.append(&original);
    gtk::DragIcon::for_drag(drag).set_child(Some(&host));
    ACTIVE_BADGE.with(|slot| {
        *slot.borrow_mut() = Some(ActiveBadge {
            host,
            original,
            fallback,
        });
    });
}

pub(crate) fn on_active_drag_changed(
    listener: impl Fn(Option<&Payload>) -> bool + 'static,
) {
    DRAG_LISTENERS.with(|slot| slot.borrow_mut().push(Box::new(listener)));
}

#[cfg(test)]
pub(crate) fn set_active_badge(badge: Option<(gtk::Label, String)>) {
    ACTIVE_BADGE.with(|slot| {
        *slot.borrow_mut() = badge.map(|(lbl, text)| {
            let host = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            host.append(&lbl);
            ActiveBadge {
                host,
                original: lbl.clone().upcast(),
                fallback: Some((lbl, text)),
            }
        });
    });
}

pub(crate) fn preview_active_badge(override_text: Option<&str>) {
    ACTIVE_BADGE.with(|slot| {
        let Some(active) = slot
            .borrow()
            .as_ref()
            .map(|a| (a.host.clone(), a.original.clone(), a.fallback.clone()))
        else {
            return;
        };
        let (host, original, fallback) = active;
        match override_text {
            Some(text) => {
                if let Some((lbl, _)) = &fallback {
                    lbl.set_label(text);
                } else {
                    clear(&host);
                    let lbl = gtk::Label::new(Some(text));
                    lbl.add_css_class("drag-badge");
                    host.append(&lbl);
                }
            }
            None => {
                if let Some((lbl, orig_text)) = &fallback {
                    lbl.set_label(orig_text);
                } else {
                    clear(&host);
                    host.append(&original);
                }
            }
        }
    });
}

pub(crate) fn preview_type_tab_hover(entering: bool) {
    if !entering {
        preview_active_badge(None);
        return;
    }
    let Some(types) = active_drag().as_ref().and_then(extract_cut_types) else {
        return;
    };
    let pal = style::tag_palette();
    let lv4 = pal.selected_lv4();
    ACTIVE_BADGE.with(|slot| {
        let Some(host) = slot.borrow().as_ref().map(|a| a.host.clone()) else {
            return;
        };
        clear(&host);
        let sh = TagShape::new(TagShapeKind::Type, 26.0);
        sh.add_css_class("tag-shape-md");
        sh.set_style(lv4);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.set_valign(gtk::Align::Center);
        let lbl = gtk::Label::new(Some(types[0].as_str()));
        lbl.add_css_class("tag-shape-type");
        row.append(&lbl);
        if types.len() > 1 {
            let sfx =
                gtk::Label::new(Some(&format!(" (+{})", types.len() - 1)));
            sfx.add_css_class("tag-shape-suffix");
            row.append(&sfx);
            sh.set_stack_layers(3);
        }
        sh.set_single_child(Some(&row));
        host.append(&sh);
    });
}

pub(crate) fn set_active_drag(payload: Option<Payload>) {
    if payload.is_none() {
        ACTIVE_BADGE.with(|slot| *slot.borrow_mut() = None);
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
        // Non-internal D&D providers lack Dragged; return None.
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
        let payload = begin_pay.borrow().clone();
        attach_drag_badge(drag, payload.as_ref(), &text);
        set_active_drag(payload);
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
        attach_drag_badge(drag, Some(&payload), &badge_text);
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
    drop_target_with_hover(widget, tx, zone, |_, _| {});
}

pub fn drop_target_with_hover(
    widget: &impl IsA<gtk::Widget>,
    tx: &Tx,
    zone: impl Fn() -> Zone + 'static,
    on_hover: impl Fn(bool, &Zone) + 'static,
) {
    let target =
        gtk::DropTarget::new(Dragged::static_type(), gdk::DragAction::COPY);
    let zone = Rc::new(zone);
    let on_hover = Rc::new(on_hover);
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
    let (enter_zone, enter_hover) = (zone.clone(), on_hover.clone());
    target.connect_enter(move |_, _, _| {
        if is_drag_blocked() {
            return gdk::DragAction::empty();
        }
        let current = enter_zone();
        if current == Zone::SideTypeTab {
            preview_type_tab_hover(true);
        }
        let accepted = match active_drag() {
            None => true,
            Some(payload) => {
                can_accept_drop(&payload, &current, is_focus_active())
            }
        };
        if accepted {
            enter_hover(true, &current);
            gdk::DragAction::COPY
        } else {
            gdk::DragAction::empty()
        }
    });
    let (leave_zone, leave_hover) = (zone.clone(), on_hover.clone());
    target.connect_leave(move |_| {
        let current = leave_zone();
        if current == Zone::SideTypeTab {
            preview_type_tab_hover(false);
        }
        leave_hover(false, &current);
    });
    let tx = tx.clone();
    target.connect_drop(move |_, value, _, _| {
        let dragged = value
            .get::<Dragged>()
            .expect("the drop target only accepts this type");
        let current = zone();
        on_hover(false, &current);
        tx.emit(Msg::Dropped(dragged.0, current));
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
    use super::{
        active_drag, is_drag_blocked, is_focus_active, set_active_drag,
        set_drag_blocked, set_focus_active, Payload,
    };
    use crate::domain::tags::parse_tag;

    #[test]
    fn thread_local_drag_flags_round_trip() {
        let proj = parse_tag("project:selector").unwrap();
        let lib_proj = Payload::Tag(proj, super::Origin::Library);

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
