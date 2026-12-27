use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::mode_model::{
    attached_max_chips_height, attached_toggle_label, SideViewMode,
    ATTACHED_CHROME_HEIGHT, ATTACHED_CREATE_HEIGHT,
};
use super::selection::{ChipEntry, TypeChipEntry};
use super::TagList;
use crate::app::Msg;
use crate::domain::db::{TagCursor, TagFilter};
use crate::kit::wrap_box::WrapBox;
use crate::kit::{button, UiShell};

pub(super) type ListingKey = (
    u64,
    SideViewMode,
    TagFilter,
    Option<u64>,
    Vec<String>,
    Vec<String>,
);

pub(super) struct Listing {
    pub(super) flow: WrapBox,
    pub(super) more: gtk::Button,
    pub(super) next: Cell<Option<TagCursor>>,
    pub(super) started: Cell<bool>,
    loaded_for: RefCell<Option<ListingKey>>,
    pub(super) chips: RefCell<Vec<ChipEntry>>,
    pub(super) type_chips: RefCell<Vec<TypeChipEntry>>,
}

impl Listing {
    pub(super) fn new(shell: &UiShell, list: TagList) -> Self {
        let more = button("さらに表示", &shell.tx, Msg::MoreTags(list));
        more.set_halign(gtk::Align::Start);
        more.set_visible(false);
        Self {
            flow: chip_wrap(),
            more,
            next: Cell::new(None),
            started: Cell::new(false),
            loaded_for: RefCell::new(None),
            chips: RefCell::new(Vec::new()),
            type_chips: RefCell::new(Vec::new()),
        }
    }

    pub(super) fn reset(&self) {
        self.flow.remove_all();
        self.more.set_visible(false);
        self.next.set(None);
        self.started.set(false);
        self.chips.borrow_mut().clear();
        self.type_chips.borrow_mut().clear();
    }

    pub(super) fn is_stale(&self, key: &ListingKey) -> bool {
        self.loaded_for.borrow().as_ref() != Some(key)
    }

    pub(super) fn renew(&self, key: ListingKey) {
        self.reset();
        self.loaded_for.replace(Some(key));
    }

    pub(super) fn sync_excluded_tags(&self, excluded: &[TypedTag]) {
        for entry in self.chips.borrow().iter() {
            let visible = !excluded.contains(&entry.tag);
            if entry.compact.root.get_visible() != visible {
                entry.compact.root.set_visible(visible);
            }
        }
    }

    pub(super) fn sync_excluded_types(&self, excluded: &[TagType]) {
        for entry in self.type_chips.borrow().iter() {
            let visible = !excluded.contains(&entry.tag_type);
            if entry.widget.get_visible() != visible {
                entry.widget.set_visible(visible);
            }
        }
    }

    pub(super) fn visible_tag_count(&self) -> usize {
        self.chips
            .borrow()
            .iter()
            .filter(|e| e.compact.root.get_visible())
            .count()
    }

    pub(super) fn visible_type_count(&self) -> usize {
        self.type_chips
            .borrow()
            .iter()
            .filter(|e| e.widget.get_visible())
            .count()
    }

    pub(super) fn cursor(&self) -> Option<TagCursor> {
        match self.started.get() {
            true => self.next.get(),
            false => Some(TagCursor::default()),
        }
    }

    pub(super) fn loaded(&self, next: Option<TagCursor>) {
        self.started.set(true);
        self.next.set(next);
        self.more.set_visible(next.is_some());
    }
}

#[derive(Clone)]
pub(super) struct AttachedCollapseState {
    pub(super) tags_scroll: gtk::ScrolledWindow,
    pub(super) selected_tag_box: gtk::Box,
    pub(super) selected_tag_section: gtk::Expander,
    pub(super) create_attach_btn: gtk::Button,
    pub(super) attached: WrapBox,
    pub(super) toggle_btn: gtk::Button,
    pub(super) expanded: Rc<Cell<bool>>,
}

impl AttachedCollapseState {
    fn hide_toggle(&self) {
        self.toggle_btn.set_visible(false);
        self.selected_tag_box
            .remove_css_class("selected-tags-frame-with-toggle");
    }

    pub(super) fn sync(&self) {
        if !self.selected_tag_box.is_visible()
            || !self.selected_tag_section.is_expanded()
        {
            self.hide_toggle();
            return;
        }
        let children = self.attached.all_children();
        if children.is_empty() {
            self.expanded.set(false);
            self.hide_toggle();
            return;
        }
        let avail_w = if self.attached.width() > 0 {
            self.attached.width()
        } else {
            (self.tags_scroll.width() - 42).max(200)
        };
        let attach_h = if self.create_attach_btn.is_visible() {
            self.create_attach_btn.height().max(ATTACHED_CREATE_HEIGHT)
        } else {
            0
        };
        let max_h = attached_max_chips_height(
            self.tags_scroll.height(),
            ATTACHED_CHROME_HEIGHT + attach_h,
        );
        let limit = self.attached.count_within_height(avail_w, max_h);
        let hidden = children.len().saturating_sub(limit);
        let Some(label) = attached_toggle_label(self.expanded.get(), hidden)
        else {
            self.expanded.set(false);
            for child in &children {
                child.set_visible(true);
            }
            self.hide_toggle();
            return;
        };
        let show_all = self.expanded.get();
        for (idx, child) in children.iter().enumerate() {
            child.set_visible(show_all || idx < limit);
        }
        self.toggle_btn.set_label(&label);
        self.toggle_btn.set_visible(true);
        self.selected_tag_box
            .add_css_class("selected-tags-frame-with-toggle");
    }

    pub(super) fn collapse(&self) {
        self.expanded.set(false);
        self.sync();
    }
}

pub(super) fn chip_wrap() -> WrapBox {
    WrapBox::new(6, 6)
}

pub(super) fn sync_wrap_compaction(
    scroller: &gtk::ScrolledWindow,
    chips: &[ChipEntry],
    last_width: &Cell<i32>,
    force: bool,
) {
    let width = scroller.width();
    if width <= 0 || (!force && width == last_width.get()) {
        return;
    }
    last_width.set(width);
    let max_w = (width - 42).max(1);
    for entry in chips {
        entry.compact.apply_max_width(max_w);
    }
}

pub(super) fn wire_wrap_compaction(
    scroller: &gtk::ScrolledWindow,
    chips: &Rc<RefCell<Vec<ChipEntry>>>,
    last_width: &Rc<Cell<i32>>,
) {
    let (sc, ch, lw) = (
        scroller.downgrade(),
        Rc::downgrade(chips),
        Rc::downgrade(last_width),
    );
    scroller.hadjustment().connect_notify_local(
        Some("page-size"),
        move |_, _| {
            let (Some(sc), Some(ch), Some(lw)) =
                (sc.upgrade(), ch.upgrade(), lw.upgrade())
            else {
                return;
            };
            sync_wrap_compaction(&sc, &ch.borrow(), &lw, false);
        },
    );
}
