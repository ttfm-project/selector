use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::{Item, TagType};

use super::paging::{should_page_near_end, step_page_check_wait};
use super::prefs::{CardSize, DefaultItemIcon, ItemIconMode, ThumbDisplayMode};
use super::thumb_view::ThumbController;
use crate::app::Msg;
use crate::domain::dnd::{DefDragItem, DropItemTarget};
use crate::domain::tags::{
    definition_key, effective_def_kind, item_path, item_title, parse_tag_title,
    DefItemKind,
};
use crate::domain::TagCatalog;
use crate::kit::dnd::{self, Payload};
use crate::kit::{set_class, UiShell};
use crate::navigation::favorites::{FavoriteIcon, FavoritesStore};

pub(in crate::browser) const HANDLE: &str = "item-drag-handle";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::browser) enum TrackKind {
    Card,
    MediaCell,
    NameCell,
    ColumnCell,
}

pub(in crate::browser) struct Shared {
    pub(in crate::browser) shell: UiShell,
    pub(in crate::browser) catalog: Rc<dyn TagCatalog>,
    pub(in crate::browser) store: gio::ListStore,
    pub(in crate::browser) selection: gtk::MultiSelection,
    pub(in crate::browser) trash_mode: Cell<bool>,
    pub(in crate::browser) rubberband_base: RefCell<Option<gtk::Bitset>>,
    pub(in crate::browser) rubberband_gen: Cell<u64>,
    pub(in crate::browser) non_trash_rb_gen: Cell<u64>,
    pub(in crate::browser) non_trash_rubberband: Cell<bool>,
    pub(in crate::browser) programmatic_selection: Cell<bool>,
    pub(in crate::browser) merging_selection: Cell<bool>,
    pub(in crate::browser) selection_anchor: Cell<Option<u32>>,
    pub(in crate::browser) all_selection_count: Cell<Option<usize>>,
    pub(in crate::browser) drag_uses_all_selection: Cell<bool>,
    pub(in crate::browser) grid_size: Cell<CardSize>,
    pub(in crate::browser) list_size: Cell<CardSize>,
    pub(in crate::browser) thumb_text_font_size: Cell<u16>,
    pub(in crate::browser) list_view: Cell<bool>,
    pub(in crate::browser) pane_size: Cell<(i32, i32)>,
    pub(in crate::browser) list_columns: RefCell<Vec<String>>,
    pub(in crate::browser) list_column_widths: RefCell<BTreeMap<String, i32>>,
    pub(in crate::browser) syncing_columns: Cell<bool>,
    pub(in crate::browser) width_save_gen: RefCell<HashMap<String, u64>>,
    pub(in crate::browser) icon_mode: RefCell<ItemIconMode>,
    pub(in crate::browser) default_item_icons:
        RefCell<BTreeMap<String, DefaultItemIcon>>,
    pub(in crate::browser) thumb_display_modes:
        RefCell<BTreeMap<String, ThumbDisplayMode>>,
    pub(in crate::browser) favorites: RefCell<FavoritesStore>,
    pub(in crate::browser) tag_icon_cache:
        RefCell<HashMap<String, (String, FavoriteIcon)>>,
    pub(in crate::browser) identicon_textures: RefCell<
        HashMap<(crate::domain::identicon::Identicon, i32, u32), gdk::Texture>,
    >,
    pub(in crate::browser) thumbs: Rc<ThumbController>,
    pub(in crate::browser) bound_cards:
        RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    pub(in crate::browser) bound_media_cells:
        RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    pub(in crate::browser) bound_name_cells:
        RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    pub(in crate::browser) bound_column_cells:
        RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    pub(in crate::browser) hovered_media_item: Cell<Option<ItemId>>,
    pub(in crate::browser) hovered_name_item: Cell<Option<ItemId>>,
    pub(in crate::browser) active_scroller:
        RefCell<Option<glib::WeakRef<gtk::ScrolledWindow>>>,
    pub(in crate::browser) pending_vis_sync: Rc<Cell<bool>>,
    pub(in crate::browser) syncing_sort: Cell<bool>,
    pub(in crate::browser) can_page: Cell<bool>,
    pub(in crate::browser) page_check_wait: Cell<u8>,
}

impl Shared {
    pub(in crate::browser) fn schedule_page_check(&self) {
        let wait = if self.can_page.get() { 2 } else { 0 };
        self.page_check_wait.set(wait);
    }

    pub(in crate::browser) fn try_emit_next_page(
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
        self.shell.tx.emit(Msg::NextPage);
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

    pub(in crate::browser) fn tick_page_check(&self) {
        let (next, ready) = step_page_check_wait(self.page_check_wait.get());
        self.page_check_wait.set(next);
        if ready {
            self.try_page_active_scroller();
        }
    }

    pub(in crate::browser) fn schedule_visible_sync(&self) {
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

    pub(in crate::browser) fn track_bound(
        &self,
        kind: TrackKind,
        list_item: &gtk::ListItem,
    ) {
        let slot = match kind {
            TrackKind::Card => &self.bound_cards,
            TrackKind::MediaCell => &self.bound_media_cells,
            TrackKind::NameCell => &self.bound_name_cells,
            TrackKind::ColumnCell => &self.bound_column_cells,
        };
        let mut list = slot.borrow_mut();
        list.retain(|w| w.upgrade().is_some_and(|cur| cur != *list_item));
        list.push(list_item.downgrade());
    }

    pub(in crate::browser) fn untrack_bound(
        &self,
        kind: TrackKind,
        list_item: &gtk::ListItem,
    ) {
        let slot = match kind {
            TrackKind::Card => &self.bound_cards,
            TrackKind::MediaCell => &self.bound_media_cells,
            TrackKind::NameCell => &self.bound_name_cells,
            TrackKind::ColumnCell => &self.bound_column_cells,
        };
        slot.borrow_mut()
            .retain(|w| w.upgrade().is_some_and(|cur| cur != *list_item));
    }

    pub(in crate::browser) fn active_list_hover(&self) -> Option<ItemId> {
        self.hovered_media_item
            .get()
            .or_else(|| self.hovered_name_item.get())
    }

    pub(in crate::browser) fn sync_list_row_hover(&self) {
        let target = self.active_list_hover();
        for slot in [&self.bound_media_cells, &self.bound_name_cells] {
            let mut list = slot.borrow_mut();
            list.retain(|weak| {
                let Some(li) = weak.upgrade() else {
                    return false;
                };
                if let Some(content) = li.child().and_then(|c| c.first_child())
                {
                    let hit = target.is_some()
                        && current(&li).map(|item| item.id) == target;
                    set_class(&content, "item-row-hover", hit);
                }
                true
            });
        }
    }

    pub(in crate::browser) fn set_list_cell_hover(
        &self,
        kind: TrackKind,
        id: Option<ItemId>,
    ) {
        let (slot, other) = match kind {
            TrackKind::MediaCell => {
                (&self.hovered_media_item, &self.hovered_name_item)
            }
            TrackKind::NameCell => {
                (&self.hovered_name_item, &self.hovered_media_item)
            }
            _ => return,
        };
        let mut changed = slot.replace(id) != id;
        if let Some(next) = id {
            if other.get().is_some_and(|prev| prev != next) {
                other.set(None);
                changed = true;
            }
        }
        if changed {
            self.sync_list_row_hover();
        }
    }

    pub(in crate::browser) fn clear_list_cell_hover_if(
        &self,
        kind: TrackKind,
        id: ItemId,
    ) {
        let slot = match kind {
            TrackKind::MediaCell => &self.hovered_media_item,
            TrackKind::NameCell => &self.hovered_name_item,
            _ => return,
        };
        if slot.get() == Some(id) {
            slot.set(None);
            self.sync_list_row_hover();
        }
    }

    pub(in crate::browser) fn clear_list_hover(&self) {
        let media = self.hovered_media_item.take().is_some();
        let name = self.hovered_name_item.take().is_some();
        if media || name {
            self.sync_list_row_hover();
        }
    }

    pub(in crate::browser) fn set_selection_drop_hover(&self, active: bool) {
        let selected = if active { self.selected() } else { Vec::new() };
        for slot in [
            &self.bound_cards,
            &self.bound_media_cells,
            &self.bound_name_cells,
        ] {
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

    pub(in crate::browser) fn clear_rubberband_base(&self) {
        self.rubberband_gen
            .set(self.rubberband_gen.get().wrapping_add(1));
        *self.rubberband_base.borrow_mut() = None;
    }

    pub(in crate::browser) fn item_at(
        &self,
        position: u32,
    ) -> Option<glib::BoxedAnyObject> {
        self.store
            .item(position)
            .and_downcast::<glib::BoxedAnyObject>()
    }

    pub(in crate::browser) fn items(&self) -> impl Iterator<Item = Item> + '_ {
        let objects = (0..self.store.n_items())
            .filter_map(|position| self.item_at(position));
        objects.map(|boxed| boxed.borrow::<Item>().clone())
    }

    pub(in crate::browser) fn selected(&self) -> Vec<ItemId> {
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

    pub(in crate::browser) fn drag_targets(&self, item: ItemId) -> Vec<ItemId> {
        let selected = self.selected();
        if selected.contains(&item) {
            selected
        } else {
            vec![item]
        }
    }

    pub(in crate::browser) fn drag(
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

pub(crate) fn def_drag_item(item: &Item) -> Option<DefDragItem> {
    match effective_def_kind(item)? {
        DefItemKind::Tag => {
            let tag = parse_tag_title(&definition_key(item))?;
            Some(DefDragItem::Tag { id: item.id, tag })
        }
        DefItemKind::Type => Some(DefDragItem::Type {
            id: item.id,
            tag_type: TagType::from(definition_key(item)),
        }),
    }
}

pub(in crate::browser) fn item_drop_target(item: &Item) -> DropItemTarget {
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

pub(in crate::browser) fn current(list_item: &gtk::ListItem) -> Option<Item> {
    let boxed = list_item.item().and_downcast::<glib::BoxedAnyObject>()?;
    let item = boxed.borrow::<Item>().clone();
    Some(item)
}
