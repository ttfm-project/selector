use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::{Item, ItemKind, TagType};

use super::super::dnd::{self, Payload};
use super::paging::{should_page_near_end, step_page_check_wait};
use super::thumb_view::ThumbController;
use crate::app::Msg;
use crate::model::dnd::{DefDragItem, DropItemTarget};
use crate::model::favorites::{FavoriteIcon, FavoritesStore};
use crate::model::tags::{
    definition_key, item_path, item_title, parse_tag_title,
};
use crate::model::view_prefs::{
    CardSize, DefaultItemIcon, ItemIconMode, ThumbDisplayMode,
};
use crate::ui::{set_class, Ctx};

pub(in crate::ui::items) const HANDLE: &str = "item-drag-handle";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui::items) enum TrackKind {
    Card,
    NameRow,
    ColumnCell,
}

pub(in crate::ui::items) struct Shared {
    pub(in crate::ui::items) ctx: Ctx,
    pub(in crate::ui::items) store: gio::ListStore,
    pub(in crate::ui::items) selection: gtk::MultiSelection,
    pub(in crate::ui::items) trash_mode: Cell<bool>,
    pub(in crate::ui::items) rubberband_base: RefCell<Option<gtk::Bitset>>,
    pub(in crate::ui::items) rubberband_gen: Cell<u64>,
    pub(in crate::ui::items) non_trash_rb_gen: Cell<u64>,
    pub(in crate::ui::items) non_trash_rubberband: Cell<bool>,
    pub(in crate::ui::items) programmatic_selection: Cell<bool>,
    pub(in crate::ui::items) merging_selection: Cell<bool>,
    pub(in crate::ui::items) selection_anchor: Cell<Option<u32>>,
    pub(in crate::ui::items) all_selection_count: Cell<Option<usize>>,
    pub(in crate::ui::items) drag_uses_all_selection: Cell<bool>,
    pub(in crate::ui::items) grid_size: Cell<CardSize>,
    pub(in crate::ui::items) list_size: Cell<CardSize>,
    pub(in crate::ui::items) thumb_text_font_size: Cell<u16>,
    pub(in crate::ui::items) list_view: Cell<bool>,
    pub(in crate::ui::items) pane_size: Cell<(i32, i32)>,
    pub(in crate::ui::items) list_columns: RefCell<Vec<String>>,
    pub(in crate::ui::items) list_column_widths: RefCell<BTreeMap<String, i32>>,
    pub(in crate::ui::items) syncing_columns: Cell<bool>,
    pub(in crate::ui::items) width_save_gen: RefCell<HashMap<String, u64>>,
    pub(in crate::ui::items) icon_mode: RefCell<ItemIconMode>,
    pub(in crate::ui::items) default_item_icons:
        RefCell<BTreeMap<String, DefaultItemIcon>>,
    pub(in crate::ui::items) thumb_display_modes:
        RefCell<BTreeMap<String, ThumbDisplayMode>>,
    pub(in crate::ui::items) favorites: RefCell<FavoritesStore>,
    pub(in crate::ui::items) tag_icon_cache:
        RefCell<HashMap<String, (String, FavoriteIcon)>>,
    pub(in crate::ui::items) identicon_textures: RefCell<
        HashMap<(crate::model::identicon::Identicon, i32, u32), gdk::Texture>,
    >,
    pub(in crate::ui::items) thumbs: Rc<ThumbController>,
    pub(in crate::ui::items) bound_cards:
        RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    pub(in crate::ui::items) bound_name_rows:
        RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    pub(in crate::ui::items) bound_column_cells:
        RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    pub(in crate::ui::items) active_scroller:
        RefCell<Option<glib::WeakRef<gtk::ScrolledWindow>>>,
    pub(in crate::ui::items) pending_vis_sync: Rc<Cell<bool>>,
    pub(in crate::ui::items) syncing_sort: Cell<bool>,
    pub(in crate::ui::items) can_page: Cell<bool>,
    pub(in crate::ui::items) page_check_wait: Cell<u8>,
}

impl Shared {
    pub(in crate::ui::items) fn schedule_page_check(&self) {
        let wait = if self.can_page.get() { 2 } else { 0 };
        self.page_check_wait.set(wait);
    }

    pub(in crate::ui::items) fn try_emit_next_page(
        &self,
        adjustment: &gtk::Adjustment,
    ) -> bool {
        let should_page = should_page_near_end(
            self.can_page.get(),
            adjustment.value(),
            adjustment.page_size(),
            adjustment.upper(),
        );
        if !should_page {
            return false;
        }
        self.can_page.set(false);
        self.page_check_wait.set(0);
        self.ctx.tx.emit(Msg::NextPage);
        true
    }

    fn try_page_active_scroller(&self) -> bool {
        let scroller = self
            .active_scroller
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade());
        let Some(scroller) = scroller else {
            return false;
        };
        self.try_emit_next_page(&scroller.vadjustment())
    }

    pub(in crate::ui::items) fn tick_page_check(&self) {
        let (next, ready) = step_page_check_wait(self.page_check_wait.get());
        self.page_check_wait.set(next);
        if ready {
            self.try_page_active_scroller();
        }
    }

    pub(in crate::ui::items) fn schedule_visible_sync(&self) {
        if self.pending_vis_sync.replace(true) {
            return;
        }
        let thumbs = self.thumbs.clone();
        let scroller_ref = self.active_scroller.borrow().clone();
        let pending = self.pending_vis_sync.clone();
        glib::idle_add_local_once(move || {
            pending.set(false);
            if let Some(scroller) = scroller_ref.and_then(|w| w.upgrade()) {
                thumbs.update_visible_range(&scroller);
            }
        });
    }

    pub(in crate::ui::items) fn track_bound(
        &self,
        kind: TrackKind,
        list_item: &gtk::ListItem,
    ) {
        let slot = match kind {
            TrackKind::Card => &self.bound_cards,
            TrackKind::NameRow => &self.bound_name_rows,
            TrackKind::ColumnCell => &self.bound_column_cells,
        };
        let mut list = slot.borrow_mut();
        list.retain(|w| w.upgrade().is_some_and(|cur| cur != *list_item));
        list.push(list_item.downgrade());
    }

    pub(in crate::ui::items) fn untrack_bound(
        &self,
        kind: TrackKind,
        list_item: &gtk::ListItem,
    ) {
        let slot = match kind {
            TrackKind::Card => &self.bound_cards,
            TrackKind::NameRow => &self.bound_name_rows,
            TrackKind::ColumnCell => &self.bound_column_cells,
        };
        slot.borrow_mut()
            .retain(|w| w.upgrade().is_some_and(|cur| cur != *list_item));
    }

    pub(in crate::ui::items) fn set_selection_drop_hover(&self, active: bool) {
        let selected = if active { self.selected() } else { Vec::new() };
        for slot in [&self.bound_cards, &self.bound_name_rows] {
            let mut list = slot.borrow_mut();
            list.retain(|weak| {
                let Some(li) = weak.upgrade() else {
                    return false;
                };
                if let Some(cell) = li.child() {
                    let hit = active
                        && current(&li)
                            .is_some_and(|item| selected.contains(&item.id));
                    set_class(&cell, "item-drop-group-active", hit);
                }
                true
            });
        }
    }

    pub(in crate::ui::items) fn clear_rubberband_base(&self) {
        self.rubberband_gen
            .set(self.rubberband_gen.get().wrapping_add(1));
        *self.rubberband_base.borrow_mut() = None;
    }

    pub(in crate::ui::items) fn item_at(
        &self,
        position: u32,
    ) -> Option<glib::BoxedAnyObject> {
        self.store
            .item(position)
            .and_downcast::<glib::BoxedAnyObject>()
    }

    pub(in crate::ui::items) fn items(
        &self,
    ) -> impl Iterator<Item = Item> + '_ {
        let objects = (0..self.store.n_items())
            .filter_map(|position| self.item_at(position));
        objects.map(|boxed| boxed.borrow::<Item>().clone())
    }

    pub(in crate::ui::items) fn selected(&self) -> Vec<ItemId> {
        let chosen = self.selection.selection();
        if chosen.is_empty() {
            return Vec::new();
        }
        (0..self.store.n_items())
            .filter(|position| chosen.contains(*position))
            .filter_map(|position| {
                self.item_at(position)
                    .map(|boxed| boxed.borrow::<Item>().id)
            })
            .collect()
    }

    pub(in crate::ui::items) fn drag_targets(
        &self,
        item: ItemId,
    ) -> Vec<ItemId> {
        let selected = self.selected();
        if selected.contains(&item) {
            selected
        } else {
            vec![item]
        }
    }

    pub(in crate::ui::items) fn drag(
        &self,
        item: &Item,
    ) -> (String, gdk::ContentProvider) {
        let selected = self.selected();
        let uses_all = selected.contains(&item.id)
            && self.all_selection_count.get().is_some();
        self.drag_uses_all_selection.set(uses_all);
        let ids = if selected.contains(&item.id) {
            selected
        } else {
            vec![item.id]
        };
        let dragged: Vec<Item> =
            self.items().filter(|i| ids.contains(&i.id)).collect();
        let defs: Vec<DefDragItem> =
            dragged.iter().filter_map(def_drag_item).collect();
        if !defs.is_empty() && defs.len() == dragged.len() {
            let label = match defs.len() {
                1 => item_title(item),
                count => format!("{count} 件の定義"),
            };
            return (label, dnd::provider(Payload::DefItems(defs), &[]));
        }
        let display_count = self
            .all_selection_count
            .get()
            .filter(|_| uses_all)
            .unwrap_or(ids.len());
        let label = match display_count {
            1 => item_title(item),
            count => format!("{count} 件のアイテム"),
        };
        let paths: Vec<_> = dragged.iter().filter_map(item_path).collect();
        (label, dnd::provider(Payload::Items(ids), &paths))
    }
}

pub(in crate::ui::items) fn def_drag_item(item: &Item) -> Option<DefDragItem> {
    match item.item_kind {
        ItemKind::Tag => {
            let tag = parse_tag_title(&definition_key(item))?;
            Some(DefDragItem::Tag { id: item.id, tag })
        }
        ItemKind::Type => Some(DefDragItem::Type {
            id: item.id,
            tag_type: TagType::from(definition_key(item)),
        }),
        _ => None,
    }
}

pub(in crate::ui::items) fn item_drop_target(item: &Item) -> DropItemTarget {
    match def_drag_item(item) {
        Some(DefDragItem::Tag { id, tag }) => {
            DropItemTarget::TagDef { id, tag }
        }
        Some(DefDragItem::Type { id, tag_type }) => {
            DropItemTarget::TypeDef { id, tag_type }
        }
        None => DropItemTarget::Normal(item.id),
    }
}

pub(in crate::ui::items) fn current(list_item: &gtk::ListItem) -> Option<Item> {
    let boxed = list_item.item().and_downcast::<glib::BoxedAnyObject>()?;
    let item = boxed.borrow::<Item>().clone();
    Some(item)
}
