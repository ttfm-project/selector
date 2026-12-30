mod cards;
mod columns;
mod delete_banner;
mod input;
pub mod layout;
mod menus;
mod paging;
pub mod prefs;
mod selection;
mod state;
#[cfg(test)]
mod tests;
mod thumb_view;
pub mod thumbnail;
mod view_menu;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::{Order, SType};
use ttfm::{Item, TagType, TypedTag};

use crate::focus::FocusOverlay;
#[cfg(test)]
use cards::{crisp_identicon_sizes, make_trash_checkbox};
use cards::{
    factory, fill_card, refresh_bound_cards, refresh_bound_media_cells,
    refresh_bound_text_thumbs,
};
use columns::{
    apply_columns, attach_columns_header_button, build_columns_header_button,
    init_columns, refresh_bound_column_cells, sync_list_column_widths,
};
pub use delete_banner::DeleteBannerIcon;
use delete_banner::{build_preview_bar, configure_confirm_label};
#[cfg(test)]
use input::should_merge_trash_rubberband;
#[cfg(test)]
use input::{
    build_shift_deselect_cursor, column_listview, paint_shift_deselect_cursor,
    SHIFT_CURSOR_HOTSPOT_X, SHIFT_CURSOR_HOTSPOT_Y, SHIFT_CURSOR_SIZE,
};
use input::{merge_rubberband_selection, route_presses};
use input::{shift_after_key, TrashShiftCursor};
use paging::{
    apply_grid_layout, list_page, watch_pane_resize, wire_ctrl_wheel_zoom,
    wire_scroller_events,
};
#[cfg(test)]
use paging::{
    should_handle_scroller_page, should_page_near_end, step_card_size_by_wheel,
    step_page_check_wait,
};
#[cfg(test)]
pub(crate) use state::def_drag_item;
#[cfg(test)]
use state::HANDLE;
use state::{Shared, TrackKind};
use thumb_view::ThumbController;
use view_menu::ViewMenu;

use crate::kit::dnd::{self, Zone};

use self::prefs::{
    clamp_thumb_text_font_size, default_list_columns,
    normalize_list_column_widths, normalize_list_columns, CardSize,
    DefaultItemIcon, ItemIconMode, ThumbDisplayMode,
    THUMB_TEXT_FONT_SIZE_DEFAULT,
};
use crate::app::Msg;
use crate::domain::TagCatalog;
use crate::focus::drafts::DraftStore;
use crate::focus::open_apps::OpenAppPref;
use crate::focus::preview::{FocusNav, FocusPreviewMode};
use crate::kit::UiShell;
use crate::navigation::favorites::FavoritesStore;
use ttfm::types::ItemId;

pub struct Items {
    pub root: gtk::Box,
    pub(in crate::browser) shared: Rc<Shared>,
    grid: gtk::GridView,
    column: gtk::ColumnView,
    grid_scroller: gtk::ScrolledWindow,
    column_scroller: gtk::ScrolledWindow,
    column_page: gtk::Overlay,
    view_menu: Rc<ViewMenu>,
    pub stack: gtk::Stack,
    shift_cursor: TrashShiftCursor,
    pub(in crate::browser) preview_bar: gtk::Box,
    preview_icon: gtk::Box,
    preview_confirm: gtk::Button,
    preview_detail: gtk::Label,
    create: gtk::Button,
    empty_create_card: gtk::Button,
    missing: Rc<RefCell<Option<TypedTag>>>,
    delete_preview_shown: Cell<bool>,
    pub focus: FocusOverlay,
}

impl Items {
    pub fn new(shell: &UiShell, catalog: Rc<dyn TagCatalog>) -> Self {
        let tx = &shell.tx;
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::MultiSelection::new(Some(store.clone()));
        let thumbs = ThumbController::new();
        let shared = Rc::new(Shared {
            shell: shell.clone(),
            catalog: catalog.clone(),
            store,
            selection: selection.clone(),
            trash_mode: Cell::new(false),
            rubberband_base: RefCell::new(None),
            rubberband_gen: Cell::new(0),
            non_trash_rb_gen: Cell::new(0),
            non_trash_rubberband: Cell::new(false),
            programmatic_selection: Cell::new(false),
            merging_selection: Cell::new(false),
            selection_anchor: Cell::new(None),
            all_selection_count: Cell::new(None),
            drag_uses_all_selection: Cell::new(false),
            grid_size: Cell::new(CardSize::default()),
            list_size: Cell::new(CardSize::default()),
            thumb_text_font_size: Cell::new(THUMB_TEXT_FONT_SIZE_DEFAULT),
            list_view: Cell::new(false),
            pane_size: Cell::new((860, 620)),
            list_columns: RefCell::new(default_list_columns()),
            list_column_widths: RefCell::new(BTreeMap::new()),
            syncing_columns: Cell::new(false),
            width_save_gen: RefCell::new(HashMap::new()),
            icon_mode: RefCell::new(ItemIconMode::default()),
            default_item_icons: RefCell::new(BTreeMap::new()),
            thumb_display_modes: RefCell::new(BTreeMap::new()),
            favorites: RefCell::new(FavoritesStore::default()),
            tag_icon_cache: RefCell::new(HashMap::new()),
            identicon_textures: RefCell::new(HashMap::new()),
            thumbs,
            bound_cards: RefCell::new(Vec::new()),
            bound_media_cells: RefCell::new(Vec::new()),
            bound_name_cells: RefCell::new(Vec::new()),
            bound_column_cells: RefCell::new(Vec::new()),
            hovered_media_item: Cell::new(None),
            hovered_name_item: Cell::new(None),
            active_scroller: RefCell::new(None),
            pending_vis_sync: Rc::new(Cell::new(false)),
            syncing_sort: Cell::new(false),
            can_page: Cell::new(false),
            page_check_wait: Cell::new(0),
        });
        let shared_drag = Rc::downgrade(&shared);
        dnd::on_active_drag_changed(move |payload| {
            let Some(sh) = shared_drag.upgrade() else {
                return false;
            };
            if payload.is_none() {
                sh.set_selection_drop_hover(false);
                sh.drag_uses_all_selection.set(false);
            }
            true
        });
        let changed = tx.clone();
        let shared_sel = Rc::downgrade(&shared);
        selection.connect_selection_changed(move |sel, _, _| {
            let Some(shared_sel) = shared_sel.upgrade() else {
                return;
            };
            if shared_sel.merging_selection.get() {
                return;
            }
            merge_rubberband_selection(sel, &shared_sel);
            if shared_sel.non_trash_rubberband.get()
                && !shared_sel.programmatic_selection.get()
                && shared_sel.all_selection_count.get().is_some()
            {
                shared_sel.all_selection_count.set(None);
                changed.emit(Msg::ClearAllSelection);
            }
            changed.emit(Msg::SelectionChanged);
        });
        let card_shared = shared.clone();
        let cards = factory(
            &shared,
            "item-card",
            true,
            TrackKind::Card,
            move |card, item, pos, _, _| {
                card.set_orientation(gtk::Orientation::Vertical);
                card.set_hexpand(true);
                fill_card(&card_shared, card, item, pos);
            },
        );
        let grid = gtk::GridView::new(Some(selection.clone()), Some(cards));
        grid.set_widget_name("items-grid-view");
        grid.add_css_class("items-grid");
        apply_grid_layout(&grid, &shared);
        let column = gtk::ColumnView::new(Some(selection));
        column.set_widget_name("items-column-view");
        init_columns(&column, &shared, tx);

        let grid_scroller = list_page(&grid, false, &shared);
        let column_scroller = list_page(&column, true, &shared);
        let column_page = gtk::Overlay::new();
        column_page.set_child(Some(&column_scroller));
        let columns_btn = build_columns_header_button(&shared);
        attach_columns_header_button(&column_page, &column, &columns_btn);
        *shared.active_scroller.borrow_mut() = Some(grid_scroller.downgrade());

        let stack = gtk::Stack::new();
        stack.set_widget_name("items-view-stack");
        stack.add_child(&grid_scroller);
        stack.add_child(&column_page);
        dnd::drop_target(&stack, tx, || Zone::Center);
        dnd::file_target(&stack, tx);

        let view_menu = Rc::new(ViewMenu::new(shell));
        view_menu.sync(
            false,
            CardSize::default(),
            CardSize::default(),
            &default_list_columns(),
            THUMB_TEXT_FONT_SIZE_DEFAULT,
        );
        wire_scroller_events(&grid_scroller, false, &shared);
        wire_scroller_events(&column_scroller, true, &shared);
        wire_ctrl_wheel_zoom(
            &stack,
            &shared,
            &grid,
            &column,
            &grid_scroller,
            &column_scroller,
            &column_page,
            &view_menu,
        );

        let overlay = gtk::Overlay::new();
        overlay.set_vexpand(true);
        overlay.set_child(Some(&stack));
        let empty_create_card = gtk::Button::new();
        empty_create_card.set_widget_name("empty-create-card");
        empty_create_card.add_css_class("item-card");
        empty_create_card.add_css_class("empty-create-card");
        empty_create_card.set_halign(gtk::Align::Start);
        empty_create_card.set_valign(gtk::Align::Start);
        empty_create_card.set_visible(false);
        empty_create_card.set_tooltip_text(Some("クリックして新規作成"));
        let empty_icon = gtk::Image::from_icon_name("document-new-symbolic");
        empty_icon.set_pixel_size(48);
        empty_icon.set_halign(gtk::Align::Center);
        empty_icon.set_valign(gtk::Align::Center);
        empty_create_card.set_child(Some(&empty_icon));
        let (empty_tx, empty_stack) = (tx.clone(), stack.downgrade());
        empty_create_card.connect_clicked(move |btn| {
            let (x, y) = empty_stack
                .upgrade()
                .and_then(|st| {
                    btn.compute_point(
                        &st,
                        &gtk::graphene::Point::new(
                            btn.width() as f32 / 2.0,
                            btn.height() as f32 / 2.0,
                        ),
                    )
                    .map(|p| (f64::from(p.x()), f64::from(p.y())))
                })
                .unwrap_or((78.0, 132.0));
            empty_tx.emit(Msg::ClickEmptyCreateCard { x, y });
        });
        overlay.add_overlay(&empty_create_card);
        let focus = FocusOverlay::new(&overlay, shell, catalog);
        watch_pane_resize(&overlay, &grid, &column, &shared);
        let shift_cursor =
            TrashShiftCursor::new(&stack, &grid, &column, &shared);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 2);
        root.set_hexpand(true);
        root.set_margin_top(2);
        let (preview_bar, preview_icon, preview_confirm, preview_detail) =
            build_preview_bar(tx);
        let create = gtk::Button::new();
        let missing = Rc::new(RefCell::new(None::<TypedTag>));
        let (creating, wanted) = (tx.clone(), missing.clone());
        create.connect_clicked(move |_| {
            if let Some(tag) = wanted.borrow().clone() {
                creating.emit(Msg::CreateTag(tag));
            }
        });
        root.append(&preview_bar);
        root.append(&create);
        root.append(&view_menu.bar);
        root.append(&overlay);
        let items = Self {
            root,
            shared,
            grid,
            column,
            grid_scroller,
            column_scroller,
            column_page,
            view_menu,
            stack,
            shift_cursor,
            preview_bar,
            preview_icon,
            preview_confirm,
            preview_detail,
            create,
            empty_create_card,
            missing,
            delete_preview_shown: Cell::new(false),
            focus,
        };
        route_presses(&items.stack, &items);
        items
    }
}

fn same_prefix_in_store(store: &gio::ListStore, items: &[Item]) -> usize {
    let limit = (store.n_items() as usize).min(items.len());
    (0..limit)
        .take_while(|&index| {
            store
                .item(index as u32)
                .and_downcast::<glib::BoxedAnyObject>()
                .is_some_and(|boxed| *boxed.borrow::<Item>() == items[index])
        })
        .count()
}

impl Items {
    pub fn set_items(&self, items: &[Item], has_more: bool) {
        self.shared.can_page.set(false);
        self.shared.page_check_wait.set(0);
        let store = &self.shared.store;
        let shown_len = store.n_items() as usize;
        let same = same_prefix_in_store(store, items);
        if same < shown_len {
            self.shared.thumbs.reset_generation();
        }
        let tail: Vec<glib::BoxedAnyObject> = items[same..]
            .iter()
            .cloned()
            .map(glib::BoxedAnyObject::new)
            .collect();
        store.splice(same as u32, (shown_len - same) as u32, &tail);
        sync_list_column_widths(&self.column, &self.shared);
        self.shared.can_page.set(has_more);
        self.shared.schedule_page_check();
        self.shared.schedule_visible_sync();
    }

    fn sync_view_menu(&self) {
        let list_view = self.shared.list_view.get();
        self.view_menu.sync(
            list_view,
            self.shared.grid_size.get(),
            self.shared.list_size.get(),
            &self.shared.list_columns.borrow(),
            self.shared.thumb_text_font_size.get(),
        );
    }

    pub fn set_empty_create_visible(&self, visible: bool) {
        self.empty_create_card.set_visible(visible);
    }

    pub fn set_all_selection_count(&self, count: Option<usize>) {
        self.shared.all_selection_count.set(count);
    }

    pub fn take_drag_uses_all_selection(&self) -> bool {
        self.shared.drag_uses_all_selection.replace(false)
    }

    pub fn set_view_menu_collapsed(&self, collapsed: bool) {
        self.view_menu.set_collapsed(collapsed);
    }

    #[cfg(test)]
    pub(crate) fn step_size_by_wheel(&self, delta: i32) -> bool {
        step_card_size_by_wheel(
            &self.shared,
            &self.stack,
            &self.grid,
            &self.column,
            &self.grid_scroller,
            &self.column_scroller,
            &self.column_page,
            &self.view_menu,
            delta,
        )
    }

    pub fn set_grid_size(&self, size: CardSize) {
        if self.shared.grid_size.get() == size {
            return;
        }
        self.shared.grid_size.set(size);
        apply_grid_layout(&self.grid, &self.shared);
        if !self.shared.list_view.get() {
            self.shared.thumbs.reset_generation();
        }
        refresh_bound_cards(&self.shared);
        self.sync_view_menu();
        self.shared.schedule_visible_sync();
        self.shared.schedule_page_check();
    }

    pub fn set_list_size(&self, size: CardSize) {
        let clamped = size.clamp_for_list();
        if self.shared.list_size.get() == clamped {
            return;
        }
        self.shared.list_size.set(clamped);
        if self.shared.list_view.get() {
            self.shared.thumbs.reset_generation();
        }
        refresh_bound_media_cells(&self.shared);
        refresh_bound_column_cells(&self.shared);
        sync_list_column_widths(&self.column, &self.shared);
        self.sync_view_menu();
        self.shared.schedule_visible_sync();
        self.shared.schedule_page_check();
    }

    pub fn set_list_columns(&self, cols: &[String]) {
        let norm = normalize_list_columns(cols);
        if norm == *self.shared.list_columns.borrow() {
            return;
        }
        *self.shared.list_columns.borrow_mut() = norm.clone();
        if self.shared.list_view.get() {
            self.shared.thumbs.reset_generation();
        }
        apply_columns(&self.column, &self.shared, &norm);
        self.sync_view_menu();
        self.shared.schedule_visible_sync();
    }

    pub fn set_list_column_widths(&self, widths: &BTreeMap<String, i32>) {
        let norm = normalize_list_column_widths(widths);
        if norm == *self.shared.list_column_widths.borrow() {
            return;
        }
        self.shared.width_save_gen.borrow_mut().clear();
        *self.shared.list_column_widths.borrow_mut() = norm;
        sync_list_column_widths(&self.column, &self.shared);
    }

    pub fn set_icon_mode(&self, mode: ItemIconMode) {
        let norm = mode.normalized();
        if norm == *self.shared.icon_mode.borrow() {
            return;
        }
        *self.shared.icon_mode.borrow_mut() = norm;
        refresh_bound_cards(&self.shared);
        refresh_bound_media_cells(&self.shared);
    }

    pub fn set_default_item_icons(
        &self,
        icons: &BTreeMap<String, DefaultItemIcon>,
    ) {
        if *self.shared.default_item_icons.borrow() == *icons {
            return;
        }
        *self.shared.default_item_icons.borrow_mut() = icons.clone();
        refresh_bound_cards(&self.shared);
        refresh_bound_media_cells(&self.shared);
    }

    pub fn invalidate_thumbnails(&self, ids: &[ItemId]) {
        if ids.is_empty() {
            return;
        }
        self.shared.thumbs.invalidate_items(ids);
        if self.shared.list_view.get() {
            refresh_bound_media_cells(&self.shared);
        } else {
            refresh_bound_cards(&self.shared);
        }
        self.shared.schedule_visible_sync();
    }

    pub fn set_thumb_display_modes(
        &self,
        modes: &BTreeMap<String, ThumbDisplayMode>,
    ) {
        if *self.shared.thumb_display_modes.borrow() == *modes {
            return;
        }
        *self.shared.thumb_display_modes.borrow_mut() = modes.clone();
        self.shared.thumbs.reset_generation();
        refresh_bound_cards(&self.shared);
        refresh_bound_media_cells(&self.shared);
        self.shared.schedule_visible_sync();
    }

    pub fn set_thumb_text_font_size(&self, size: u16) {
        let clamped = clamp_thumb_text_font_size(size);
        if self.shared.thumb_text_font_size.get() == clamped {
            return;
        }
        self.shared.thumb_text_font_size.set(clamped);
        self.shared.thumbs.set_text_font_size(clamped);
        refresh_bound_text_thumbs(&self.shared);
        self.sync_view_menu();
    }

    pub fn set_favorites(&self, store: &FavoritesStore) {
        if store.icons == self.shared.favorites.borrow().icons {
            return;
        }
        *self.shared.favorites.borrow_mut() = store.clone();
        self.shared.tag_icon_cache.borrow_mut().clear();
        refresh_bound_cards(&self.shared);
        refresh_bound_media_cells(&self.shared);
    }

    pub fn item_main_icon_widget(
        &self,
        item: &Item,
        pixel_size: i32,
    ) -> gtk::Widget {
        cards::build_item_icon(&self.shared, &self.root, item, pixel_size)
    }

    pub fn order(&self) -> Vec<Order> {
        let sorter = self.column.sorter();
        let sorter = sorter.and_downcast::<gtk::ColumnViewSorter>();
        let sorted = sorter.as_ref().and_then(|s| s.primary_sort_column());
        let Some(id) = sorted.and_then(|column| column.id()) else {
            return vec![Order::desc(SType::Rank)];
        };
        let tag_type = TagType::from(id.as_str());
        let descending = sorter.is_some_and(|sorter| {
            sorter.primary_sort_order() == gtk::SortType::Descending
        });
        if descending {
            vec![Order::desc(tag_type)]
        } else {
            vec![Order::asc(tag_type)]
        }
    }

    pub fn set_focus_preview_mode(&self, mode: FocusPreviewMode) {
        self.focus.set_focus_preview_mode(mode);
    }

    pub fn set_focus_preview_enabled(&self, enabled: &BTreeMap<String, bool>) {
        self.focus.set_focus_preview_enabled(enabled);
    }

    pub fn set_focus_nav(&self, nav: Option<FocusNav>) {
        self.focus.set_focus_nav(nav);
    }

    pub fn set_focus_text_font_size(&self, size: u16) {
        self.focus.set_focus_text_font_size(size);
    }

    pub fn set_focus_tag_completer(
        &self,
        completer: Rc<dyn crate::domain::QueryCompleter>,
    ) {
        self.focus.set_tag_area_completer(completer);
    }

    pub fn sync_focus_tag_prefs(
        &self,
        view_mode: crate::focus::tag_area::model::FocusTagViewMode,
        collapsed: bool,
        manual_width: Option<i32>,
        manual_stowed_height: Option<i32>,
        stowed_overrides: crate::focus::tag_area::model::StowedOverrides,
    ) {
        self.focus.sync_tag_area_prefs(
            view_mode,
            collapsed,
            manual_width,
            manual_stowed_height,
            stowed_overrides,
        );
    }

    pub fn sync_focus_tag_area(
        &self,
        tags: &[(TypedTag, usize)],
        target_count: usize,
        readonly: bool,
        can_mutate: bool,
    ) {
        self.focus
            .sync_tag_area_tags(tags, target_count, readonly, can_mutate);
    }

    pub fn set_open_app_overrides(
        &self,
        overrides: &BTreeMap<String, OpenAppPref>,
    ) {
        self.focus.set_open_app_overrides(overrides);
    }

    pub fn begin_inline_edit(
        &self,
        item_id: ItemId,
        base_text: String,
        base_hash: u64,
        fingerprint: Option<String>,
        restored_draft: Option<String>,
        draft_store: DraftStore,
    ) {
        self.focus.begin_inline_edit(
            item_id,
            base_text,
            base_hash,
            fingerprint,
            restored_draft,
            draft_store,
        );
    }

    pub fn end_inline_edit(&self) {
        self.focus.end_inline_edit();
    }

    pub fn active_editor_text(&self) -> Option<(ItemId, u64, String)> {
        self.focus.active_editor_text()
    }

    pub fn flush_active_draft(&self) -> Result<bool, String> {
        self.focus.flush_active_draft()
    }

    pub fn draft_flusher(&self) -> impl Fn() + 'static {
        self.focus.draft_flusher()
    }

    pub fn show_delete_preview(
        &self,
        banner: Option<(DeleteBannerIcon, &str, &str, bool)>,
    ) {
        self.delete_preview_shown.set(banner.is_some());
        self.preview_bar.set_visible(banner.is_some());
        let Some((icon, confirm_label, detail, can_confirm)) = banner else {
            return;
        };
        let target = icon.widget_name();
        let mut child = self.preview_icon.first_child();
        while let Some(w) = child {
            w.set_visible(w.widget_name() == target);
            child = w.next_sibling();
        }
        self.preview_confirm.set_label(confirm_label);
        configure_confirm_label(&self.preview_confirm);
        self.preview_confirm.set_sensitive(can_confirm);
        self.preview_detail.set_text(detail);
    }

    pub fn show(
        &self,
        list_view: bool,
        trash_mode: bool,
        focused: &[Item],
        stage_pin: Option<bool>,
        focus_type_props: &[String],
        missing: Option<TypedTag>,
    ) {
        let mode_changed = self.shared.list_view.get() != list_view;
        self.shared.list_view.set(list_view);
        let scroller = if list_view {
            &self.column_scroller
        } else {
            &self.grid_scroller
        };
        *self.shared.active_scroller.borrow_mut() = Some(scroller.downgrade());
        if list_view {
            self.stack.set_visible_child(&self.column_page);
        } else {
            self.stack.set_visible_child(&self.grid_scroller);
        }
        if mode_changed {
            self.shared.thumbs.reset_generation();
            if list_view {
                refresh_bound_media_cells(&self.shared);
            } else {
                refresh_bound_cards(&self.shared);
            }
            self.shared.schedule_visible_sync();
            self.shared.schedule_page_check();
        }
        self.sync_view_menu();
        let trash_changed = self.shared.trash_mode.get() != trash_mode;
        self.sync_trash_checkboxes(trash_mode);
        if trash_changed {
            sync_list_column_widths(&self.column, &self.shared);
        }
        let has_focus = self.focus.show_focus(
            focused,
            stage_pin,
            focus_type_props,
            self.delete_preview_shown.get(),
            self.root.width(),
        );
        if !list_view || has_focus {
            self.shared.clear_list_hover();
        }
        crate::kit::set_class(&self.stack, "dimmed-bg", has_focus);
        self.stack.set_can_target(!has_focus);
        self.create.set_visible(missing.is_some());
        if let Some(tag) = &missing {
            self.create
                .set_label(&format!("＋ タグ '{tag}' を作成する"));
        }
        self.missing.replace(missing);
    }

    pub fn start_focus_title_edit(&self) -> bool {
        self.focus.start_title_edit()
    }
}
