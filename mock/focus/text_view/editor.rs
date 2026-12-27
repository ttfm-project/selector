use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;

use super::{
    apply_font_size_tag, schedule_syntax_highlight, update_gutter_width,
};
use crate::focus::drafts::DraftStore;

const DRAFT_DEBOUNCE_MS: u64 = 350;

pub struct TextEditInit {
    pub item_id: ItemId,
    pub base_text: String,
    pub base_hash: u64,
    pub fingerprint: Option<String>,
    pub generation: u64,
    pub restored_draft: Option<String>,
    pub draft_store: DraftStore,
    pub dirty_dot: gtk::Box,
}

struct DraftTracker {
    item_id: ItemId,
    base_text: String,
    base_hash: u64,
    fingerprint: Option<String>,
    draft_store: DraftStore,
    draft_timer: Rc<RefCell<Option<glib::SourceId>>>,
}

impl DraftTracker {
    fn cancel_timer(&self) {
        if let Some(source) = self.draft_timer.borrow_mut().take() {
            source.remove();
        }
    }
}

#[derive(Clone)]
pub struct ActiveTextEditor {
    pub item_id: ItemId,
    pub base_text: String,
    pub base_hash: u64,
    pub fingerprint: Option<String>,
    pub generation: u64,
    pub buffer: gtk::TextBuffer,
    pub draft_store: DraftStore,
    pub draft_timer: Rc<RefCell<Option<glib::SourceId>>>,
}

impl ActiveTextEditor {
    pub fn current_text(&self) -> String {
        let (start, end) = (self.buffer.start_iter(), self.buffer.end_iter());
        self.buffer.text(&start, &end, false).to_string()
    }

    pub fn cancel_timer(&self) {
        if let Some(source) = self.draft_timer.borrow_mut().take() {
            source.remove();
        }
    }

    pub fn flush_draft(&self) -> Result<bool, String> {
        self.cancel_timer();
        let current = self.current_text();
        if current == self.base_text {
            self.draft_store.remove(self.item_id)?;
            return Ok(false);
        }
        self.draft_store.save(
            self.item_id,
            self.base_hash,
            &current,
            self.fingerprint.as_deref(),
        )?;
        Ok(true)
    }
}

pub(super) fn wire_edit_buffer(
    tv: &gtk::TextView,
    gutter: Option<&gtk::DrawingArea>,
    font_size: &Rc<Cell<u16>>,
    source_path: Option<&Path>,
    init: TextEditInit,
) -> ActiveTextEditor {
    let buffer = tv.buffer();
    let base_hash = init.base_hash;
    buffer.set_enable_undo(true);
    buffer.begin_irreversible_action();
    buffer.set_text(&init.base_text);
    apply_font_size_tag(&buffer, font_size.get());
    buffer.end_irreversible_action();

    if let Some(draft) = init
        .restored_draft
        .as_deref()
        .filter(|draft| *draft != init.base_text)
    {
        buffer.begin_user_action();
        let (mut start, mut end) = (buffer.start_iter(), buffer.end_iter());
        buffer.delete(&mut start, &mut end);
        buffer.insert(&mut start, draft);
        buffer.end_user_action();
        apply_font_size_tag(&buffer, font_size.get());
        schedule_syntax_highlight(&buffer, draft, source_path);
        init.dirty_dot.set_visible(true);
    } else {
        schedule_syntax_highlight(&buffer, &init.base_text, source_path);
        init.dirty_dot.set_visible(false);
    }

    let timer: Rc<RefCell<Option<glib::SourceId>>> =
        Rc::new(RefCell::new(None));
    let tracker = DraftTracker {
        item_id: init.item_id,
        base_text: init.base_text.clone(),
        base_hash,
        fingerprint: init.fingerprint.clone(),
        draft_store: init.draft_store.clone(),
        draft_timer: timer.clone(),
    };
    let active = ActiveTextEditor {
        item_id: init.item_id,
        base_text: init.base_text,
        base_hash,
        fingerprint: init.fingerprint,
        generation: init.generation,
        buffer: buffer.clone(),
        draft_store: init.draft_store,
        draft_timer: timer,
    };

    let (dot_weak, fs_chg, gutter_weak) = (
        init.dirty_dot.downgrade(),
        font_size.clone(),
        gutter.map(|g| g.downgrade()),
    );
    // Capture DraftTracker (no strong TextBuffer ref) to avoid a cycle.
    buffer.connect_changed(move |buf| {
        let cur = {
            let (s, e) = (buf.start_iter(), buf.end_iter());
            buf.text(&s, &e, false).to_string()
        };
        let dirty = cur != tracker.base_text;
        if let Some(dot) = dot_weak.upgrade() {
            dot.set_visible(dirty);
        }
        apply_font_size_tag(buf, fs_chg.get());
        if let Some(g) = gutter_weak.as_ref().and_then(|g| g.upgrade()) {
            update_gutter_width(&g, buf, fs_chg.get());
            g.queue_draw();
        }
        tracker.cancel_timer();
        if !dirty {
            // Best-effort cleanup inside GTK signal; flush_draft reports errors.
            let _ = tracker.draft_store.remove(tracker.item_id);
            return;
        }
        let timer_slot = tracker.draft_timer.clone();
        let timer_cb = timer_slot.clone();
        let store = tracker.draft_store.clone();
        let item_id = tracker.item_id;
        let base_hash = tracker.base_hash;
        let fingerprint = tracker.fingerprint.clone();
        let source = glib::timeout_add_local_once(
            Duration::from_millis(DRAFT_DEBOUNCE_MS),
            move || {
                timer_cb.borrow_mut().take();
                // Best-effort debounced autosave; flush_draft reports errors.
                let _ = store.save(
                    item_id,
                    base_hash,
                    &cur,
                    fingerprint.as_deref(),
                );
            },
        );
        timer_slot.borrow_mut().replace(source);
    });
    active
}
