use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::graphene;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::dnd::{self, Origin, Payload, Zone};
use super::identicon::{label_identicon_widget, CompactTagChip};
use super::wrap_box::WrapBox;
use super::{
    button, clear, context_menu, on_click, scrolled, set_class,
    stack_icon_widget, tag_menu, type_menu, Ctx, Tx,
};
use crate::app::Msg;
use crate::model::db::{TagCursor, TagFilter, TypeEntry, TypeMatch, TAG_PAGE};
use crate::model::identicon::{
    is_always_icon_label, plan_label_compaction, should_compact_single,
    CompactSlot,
};
use crate::model::query::{ChipQueryRole, QueryChipStates, QueryFunc};
use crate::model::stage::{
    is_collapsed_stage_visible, rects_overlap, stage_temp_rank_class,
    visible_stage_chip_count, ChipSelection, Rect, StageEntry, StageId,
    StageShelf, Staged, TagSelection, TypeSelection,
};
use crate::model::tags::{
    can_untag, definable_tag, definable_type, format_tag_display,
    format_tag_label, format_tags_for_clipboard, is_editable, tag_text,
    tags_definition_query, types_definition_query,
};
pub use crate::model::ui_prefs::ClickMode;
use crate::model::ui_prefs::ClickModePrefs;

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Tags,
    Types,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideAddKind {
    Attach,
    CreateTag,
    CreateType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagList {
    User,
    System,
    Bottom,
    SystemOpened,
}

#[derive(Clone)]
struct ChipEntry {
    tag: TypedTag,
    compact: CompactTagChip,
    base_class: &'static str,
    base_display: String,
    base_tooltip: String,
}

struct Listing {
    flow: WrapBox,
    more: gtk::Button,
    next: Cell<Option<TagCursor>>,
    started: Cell<bool>,
    loaded_for: RefCell<Option<(u64, bool, TagFilter)>>,
    chips: RefCell<Vec<ChipEntry>>,
    type_chips: RefCell<Vec<TypeChipEntry>>,
}

impl Listing {
    fn new(ctx: &Ctx, list: TagList) -> Self {
        let more = button("さらに表示", &ctx.tx, Msg::MoreTags(list));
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

    fn reset(&self) {
        self.flow.remove_all();
        self.more.set_visible(false);
        self.next.set(None);
        self.started.set(false);
        self.chips.borrow_mut().clear();
        self.type_chips.borrow_mut().clear();
    }

    fn is_stale(&self, key: &(u64, bool, TagFilter)) -> bool {
        self.loaded_for.borrow().as_ref() != Some(key)
    }

    fn renew(&self, key: (u64, bool, TagFilter)) {
        self.reset();
        self.loaded_for.replace(Some(key));
    }

    fn invalidate(&self) {
        self.loaded_for.borrow_mut().take();
    }

    fn cursor(&self) -> Option<TagCursor> {
        match self.started.get() {
            true => self.next.get(),
            false => Some(TagCursor::default()),
        }
    }

    fn loaded(&self, next: Option<TagCursor>) {
        self.started.set(true);
        self.next.set(next);
        self.more.set_visible(next.is_some());
    }
}

#[derive(Clone)]
struct GhostEntry {
    entry: gtk::Entry,
    ghost: Rc<RefCell<Option<String>>>,
    focused: Rc<Cell<bool>>,
    suppress_ghost_once: Rc<Cell<bool>>,
    focus_gen: Rc<Cell<u64>>,
    suppress_change: Rc<Cell<bool>>,
    pending: Rc<RefCell<Option<glib::SourceId>>>,
    tx: Tx,
}

#[derive(Clone)]
struct Finder {
    root: gtk::Box,
    input: GhostEntry,
    pin: gtk::ToggleButton,
    pending: Rc<RefCell<Option<glib::SourceId>>>,
    tx: Tx,
}

const TYPING_PAUSE: Duration = Duration::from_millis(250);

fn cancel_pending(pending: &Rc<RefCell<Option<glib::SourceId>>>) {
    if let Some(waiting) = pending.take() {
        waiting.remove();
    }
}

fn schedule_refresh(tx: &Tx, pending: &Rc<RefCell<Option<glib::SourceId>>>) {
    cancel_pending(pending);
    let (typed, done) = (tx.clone(), pending.clone());
    let waiting = glib::timeout_add_local_once(TYPING_PAUSE, move || {
        done.take();
        typed.emit(Msg::Refresh);
    });
    pending.replace(Some(waiting));
}

impl GhostEntry {
    fn new(
        tx: &Tx,
        pending: &Rc<RefCell<Option<glib::SourceId>>>,
        tooltip: &str,
    ) -> Self {
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("*"));
        entry.set_hexpand(true);
        entry.add_css_class("finder-entry");
        entry.set_tooltip_text(Some(tooltip));
        let ge = Self {
            entry: entry.clone(),
            ghost: Rc::default(),
            focused: Rc::new(Cell::new(false)),
            suppress_ghost_once: Rc::new(Cell::new(false)),
            focus_gen: Rc::new(Cell::new(0)),
            suppress_change: Rc::new(Cell::new(false)),
            pending: pending.clone(),
            tx: tx.clone(),
        };

        let changed_ge = ge.clone();
        entry.connect_changed(move |e| {
            if changed_ge.suppress_change.get() {
                return;
            }
            if !e.text().is_empty() {
                changed_ge.ghost.borrow_mut().take();
                e.set_placeholder_text(Some("*"));
            }
            schedule_refresh(&changed_ge.tx, &changed_ge.pending);
        });

        let state_ge = ge.clone();
        entry.connect_state_flags_changed(move |e, _| {
            if super::focused_within(e) {
                state_ge.on_focus_in();
            } else {
                state_ge.on_focus_out();
            }
        });

        let focus = gtk::EventControllerFocus::new();
        let enter_ge = ge.clone();
        focus.connect_enter(move |_| enter_ge.on_focus_in());
        let leave_ge = ge.clone();
        focus.connect_leave(move |_| leave_ge.on_focus_out());
        entry.add_controller(focus);

        let act_ge = ge.clone();
        entry.connect_activate(move |e| {
            cancel_pending(&act_ge.pending);
            act_ge.tx.emit(Msg::Refresh);
            clear_window_focus(e);
        });

        let keys = gtk::EventControllerKey::new();
        let key_ge = ge.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            let erase = matches!(key, gdk::Key::BackSpace | gdk::Key::Delete);
            if erase && key_ge.clear_ghost_if_empty() {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        entry.add_controller(keys);

        ge
    }

    fn on_focus_in(&self) {
        if self.focused.replace(true) {
            return;
        }
        if self.suppress_ghost_once.replace(false) {
            return;
        }
        let cur = self.entry.text().trim().to_string();
        if cur.is_empty() || cur == "*" {
            return;
        }
        self.ghost.replace(Some(cur.clone()));
        self.entry.set_placeholder_text(Some(&cur));
        self.suppress_change.set(true);
        self.entry.set_text("");
        self.suppress_change.set(false);
    }

    fn on_focus_out(&self) {
        self.suppress_ghost_once.set(false);
        if !self.focused.replace(false) {
            return;
        }
        if !self.entry.text().is_empty() {
            return;
        }
        let Some(prev) = self.ghost.borrow_mut().take() else {
            return;
        };
        self.entry.set_placeholder_text(Some("*"));
        self.suppress_change.set(true);
        self.entry.set_text(&prev);
        self.suppress_change.set(false);
    }

    fn clear_ghost_if_empty(&self) -> bool {
        if self.entry.text().is_empty() && self.ghost.borrow().is_some() {
            self.ghost.borrow_mut().take();
            self.entry.set_placeholder_text(Some("*"));
            cancel_pending(&self.pending);
            self.tx.emit(Msg::Refresh);
            return true;
        }
        false
    }

    fn set_value(&self, text: &str, immediate: bool) {
        self.focus_gen.set(self.focus_gen.get().wrapping_add(1));
        self.suppress_ghost_once.set(false);
        self.ghost.borrow_mut().take();
        self.entry.set_placeholder_text(Some("*"));
        if immediate {
            cancel_pending(&self.pending);
            self.suppress_change.set(true);
            self.entry.set_text(text);
            self.suppress_change.set(false);
        } else {
            self.entry.set_text(text);
        }
    }

    fn focus_for_edit(&self) {
        self.suppress_ghost_once.set(!self.focused.get());
        self.entry.grab_focus_without_selecting();
        self.entry.set_position(-1);
    }

    fn set_value_for_edit(&self, text: &str) {
        self.set_value(text, true);
        if text.is_empty() {
            return;
        }
        self.focus_for_edit();
        let gen = self.focus_gen.get();
        let ge = self.clone();
        glib::idle_add_local_once(move || {
            if ge.focus_gen.get() == gen && !super::focused_within(&ge.entry) {
                ge.focus_for_edit();
            }
        });
    }

    fn effective_text(&self) -> String {
        let raw = if !self.entry.text().is_empty() {
            self.entry.text().trim().to_string()
        } else {
            self.ghost
                .borrow()
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_string()
        };
        if raw == "*" {
            String::new()
        } else {
            raw
        }
    }

    fn has_value(&self) -> bool {
        !self.effective_text().is_empty()
    }
}

fn is_widget_inside(
    widget: &gtk::Widget,
    container: &impl IsA<gtk::Widget>,
) -> bool {
    *widget == *container.upcast_ref::<gtk::Widget>()
        || widget.is_ancestor(container)
}

fn should_clear_finder_focus(
    picked: Option<&gtk::Widget>,
    input: &gtk::Entry,
) -> bool {
    !picked.is_some_and(|w| is_widget_inside(w, input))
}

fn clear_window_focus(widget: &impl IsA<gtk::Widget>) {
    if let Some(window) = widget.root().and_downcast::<gtk::Window>() {
        gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
    }
}

fn finder_has_focus(input: &gtk::Entry) -> bool {
    super::focused_within(input)
}

fn finder_pin_visual(pinned: bool) -> (&'static str, &'static str) {
    if pinned {
        ("edit-clear-symbolic", "固定を解除してクリア")
    } else {
        ("view-pin-symbolic", "絞り込みを固定")
    }
}

fn apply_finder_pin_visual(pin: &gtk::ToggleButton, pinned: bool) {
    let (icon, tooltip) = finder_pin_visual(pinned);
    pin.set_icon_name(icon);
    pin.set_tooltip_text(Some(tooltip));
    set_class(pin, "finder-pinned", pinned);
}

impl Finder {
    fn new(tx: &Tx) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("finder-box");
        root.set_tooltip_text(Some(
            "絞り込み (無ければ追加できます / タグ・Type ドロップで絞込)",
        ));
        let lens = gtk::Image::from_icon_name("system-search-symbolic");
        lens.add_css_class("finder-lens");
        let pending = Rc::new(RefCell::new(None));
        let input = GhostEntry::new(
            tx,
            &pending,
            "絞り込み (例: todo / status:todo / status:)",
        );
        let pin = gtk::ToggleButton::new();
        pin.set_widget_name("finder-pin");
        pin.add_css_class("flat");
        pin.add_css_class("finder-pin");
        apply_finder_pin_visual(&pin, false);
        pin.set_opacity(0.45);
        root.append(&lens);
        root.append(&input.entry);
        root.append(&pin);
        dnd::drop_target(&root, tx, || Zone::SideFinder);

        let finder = Self {
            root,
            input,
            pin,
            pending,
            tx: tx.clone(),
        };

        let pin_finder = finder.clone();
        finder.pin.connect_toggled(move |btn| {
            let pinned = btn.is_active();
            apply_finder_pin_visual(btn, pinned);
            if !pinned {
                pin_finder.reset_now();
            } else {
                btn.set_opacity(1.0);
            }
        });

        let esc_finder = finder.clone();
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if !esc_finder.is_pinned() && esc_finder.has_any_filter() {
                esc_finder.reset_now();
                clear_window_focus(&esc_finder.root);
                return glib::Propagation::Stop;
            }
            if finder_has_focus(&esc_finder.input.entry) {
                clear_window_focus(&esc_finder.root);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        finder.root.add_controller(keys);

        finder
    }

    fn reset_quiet(&self) {
        cancel_pending(&self.pending);
        self.input.set_value("", true);
        set_class(&self.root, "finder-active", false);
    }

    fn reset_now(&self) {
        self.reset_quiet();
        self.tx.emit(Msg::Refresh);
    }

    fn reset(&self) {
        self.reset_quiet();
    }

    fn set_filter(&self, query: &str) {
        self.input.set_value_for_edit(query);
    }

    fn filter(&self) -> TagFilter {
        TagFilter::parse(&self.input.effective_text())
    }

    fn raw_text(&self) -> String {
        self.input.effective_text()
    }

    fn has_any_filter(&self) -> bool {
        self.input.has_value()
    }

    fn is_pinned(&self) -> bool {
        self.pin.is_active()
    }

    #[cfg(test)]
    fn set_pinned(&self, pinned: bool) {
        self.pin.set_active(pinned);
    }

    fn sync(&self) {
        let active = !self.filter().is_empty();
        let pinned = self.pin.is_active();
        set_class(&self.root, "finder-active", active);
        apply_finder_pin_visual(&self.pin, pinned);
        self.pin
            .set_opacity(if active || pinned { 1.0 } else { 0.45 });
    }
}

fn replaced<T: PartialEq>(shown: &RefCell<T>, next: T) -> bool {
    let changed = *shown.borrow() != next;
    if changed {
        shown.replace(next);
    }
    changed
}

fn chip_wrap() -> WrapBox {
    WrapBox::new(6, 6)
}

fn page(content: &[&gtk::Widget]) -> gtk::ScrolledWindow {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for widget in content {
        list.append(*widget);
    }
    scrolled(&list, false)
}

fn load_at_bottom(page: &gtk::ScrolledWindow, ctx: &Ctx, list: TagList) {
    let tx = ctx.tx.clone();
    page.connect_edge_reached(move |_, edge| {
        if edge == gtk::PositionType::Bottom {
            tx.emit(Msg::MoreTags(list));
        }
    });
}

fn widget_rect(
    widget: &gtk::Widget,
    relative_to: &impl IsA<gtk::Widget>,
) -> Option<Rect> {
    if !widget.is_mapped() {
        return None;
    }
    let width = widget.width() as f32;
    let height = widget.height() as f32;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let pt = widget.compute_point(relative_to, &graphene::Point::zero())?;
    Some(Rect {
        left: pt.x(),
        top: pt.y(),
        right: pt.x() + width,
        bottom: pt.y() + height,
    })
}

fn apply_chip_visual(
    widget: &gtk::Widget,
    base_class: &str,
    role: Option<ChipQueryRole>,
    exact: bool,
) {
    let selected = role == Some(ChipQueryRole::Or);
    set_class(widget, "tag-chip-selected", selected);
    set_class(widget, base_class, !selected);
    set_class(widget, "tag-chip-exact", exact);
    set_class(
        widget,
        "tag-chip-query-and",
        role == Some(ChipQueryRole::And),
    );
    set_class(
        widget,
        "tag-chip-query-not",
        role == Some(ChipQueryRole::Not),
    );
    set_class(
        widget,
        "tag-chip-query-nest",
        role == Some(ChipQueryRole::Nest),
    );
}

trait SelectableChip<T> {
    fn key(&self) -> &T;
    fn widget(&self) -> &gtk::Widget;
    fn set_visual(&self, role: Option<ChipQueryRole>, exact: bool);
}

impl SelectableChip<TypedTag> for ChipEntry {
    fn key(&self) -> &TypedTag {
        &self.tag
    }

    fn widget(&self) -> &gtk::Widget {
        self.compact.root.upcast_ref()
    }

    fn set_visual(&self, role: Option<ChipQueryRole>, exact: bool) {
        apply_chip_visual(
            self.compact.root.upcast_ref(),
            self.base_class,
            role,
            exact,
        );
    }
}

#[derive(Clone)]
struct TypeChipEntry {
    tag_type: TagType,
    match_kind: TypeMatch,
    widget: gtk::Label,
}

impl SelectableChip<TagType> for TypeChipEntry {
    fn key(&self) -> &TagType {
        &self.tag_type
    }

    fn widget(&self) -> &gtk::Widget {
        self.widget.upcast_ref()
    }

    fn set_visual(&self, role: Option<ChipQueryRole>, exact: bool) {
        let w = self.widget.upcast_ref();
        apply_chip_visual(
            w,
            "tag-chip",
            role,
            exact || self.match_kind == TypeMatch::Exact,
        );
        set_class(
            w,
            "tag-chip-indirect",
            self.match_kind == TypeMatch::Indirect,
        );
    }
}

fn sync_chip_classes<T: Clone + PartialEq, C: SelectableChip<T>>(
    chips: &[C],
    selection: &ChipSelection<T>,
    focus_active: bool,
    use_selection: bool,
    query_role: impl Fn(&T) -> Option<ChipQueryRole>,
    exact_match: impl Fn(&T) -> bool,
) {
    for entry in chips {
        let key = entry.key();
        let role = if focus_active {
            selection.contains(key).then_some(ChipQueryRole::Or)
        } else if !use_selection {
            query_role(key)
        } else if selection.contains(key) {
            Some(ChipQueryRole::Or)
        } else {
            query_role(key).filter(|r| *r != ChipQueryRole::Or)
        };
        entry.set_visual(role, exact_match(key));
    }
}

fn drag_hits<T: Clone, C: SelectableChip<T>>(
    chips: &[C],
    rect: Rect,
    overlay: &gtk::Overlay,
) -> Vec<T> {
    chips
        .iter()
        .filter_map(|entry| {
            let r = widget_rect(entry.widget(), overlay)?;
            rects_overlap(rect, r).then(|| entry.key().clone())
        })
        .collect()
}

fn sync_wrap_compaction(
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

fn wire_wrap_compaction(
    scroller: &gtk::ScrolledWindow,
    chips: &Rc<RefCell<Vec<ChipEntry>>>,
    last_width: &Rc<Cell<i32>>,
) {
    let (sc, ch, lw) = (scroller.clone(), chips.clone(), last_width.clone());
    scroller.hadjustment().connect_notify_local(
        Some("page-size"),
        move |_, _| {
            sync_wrap_compaction(&sc, &ch.borrow(), &lw, false);
        },
    );
}

const ATTACHED_FALLBACK_VIEWPORT_HEIGHT: i32 = 600;
const ATTACHED_CHROME_HEIGHT: i32 = 56;
const ATTACHED_CREATE_HEIGHT: i32 = 32;

fn attached_max_chips_height(viewport_height: i32, chrome_height: i32) -> i32 {
    let base = if viewport_height > 0 {
        viewport_height
    } else {
        ATTACHED_FALLBACK_VIEWPORT_HEIGHT
    };
    ((base / 3) - chrome_height.max(0)).max(1)
}

fn attached_toggle_label(
    expanded: bool,
    hidden_count: usize,
) -> Option<String> {
    if hidden_count == 0 {
        return None;
    }
    if expanded {
        return Some("折りたたむ".to_string());
    }
    Some(format!("全て表示 (残り {hidden_count} 件)"))
}

#[derive(Clone)]
struct AttachedCollapseState {
    tags_scroll: gtk::ScrolledWindow,
    selected_tag_box: gtk::Box,
    selected_tag_section: gtk::Expander,
    create_attach_btn: gtk::Button,
    attached: WrapBox,
    toggle_btn: gtk::Button,
    expanded: Rc<Cell<bool>>,
}

impl AttachedCollapseState {
    fn hide_toggle(&self) {
        self.toggle_btn.set_visible(false);
        self.selected_tag_box
            .remove_css_class("selected-tags-frame-with-toggle");
    }

    fn sync(&self) {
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

    fn collapse(&self) {
        self.expanded.set(false);
        self.sync();
    }
}

fn type_chip_text(tag_type: &TagType) -> String {
    format!("{tag_type}:")
}

fn sort_attached_tags_for_filter(
    tags: &mut [(TypedTag, usize)],
    filter: &TagFilter,
) {
    if !filter.is_empty() {
        tags.sort_by_key(|(tag, _)| !filter.is_exact_tag(tag));
    }
}

fn attached_types_for_filter(
    tags: &[(TypedTag, usize)],
    filter: &TagFilter,
) -> Vec<TypeEntry> {
    let mut types: Vec<TypeEntry> = Vec::new();
    for (tag, _) in tags {
        let kind = tag.tag_type();
        if kind.to_string().eq_ignore_ascii_case("null") {
            continue;
        }
        let match_kind = filter.classify_type(&kind);
        if !filter.is_empty()
            && match_kind == TypeMatch::Indirect
            && !filter.admits(tag)
        {
            continue;
        }
        if !types.iter().any(|entry| entry.tag_type == kind) {
            types.push(TypeEntry {
                tag_type: kind,
                match_kind,
            });
        }
    }
    if !filter.is_empty() {
        types.sort_by_key(|entry| entry.match_kind);
    }
    types
}

fn can_attach_wanted(
    text: &str,
    attached: &[(TypedTag, usize)],
    targets: usize,
) -> bool {
    if targets == 0 {
        return false;
    }
    let Ok(tag) = definable_tag(text) else {
        return false;
    };
    !attached
        .iter()
        .any(|(held, count)| *held == tag && *count == targets)
}

fn resolve_drag_origin(
    targets: &[TypedTag],
    attached: &[TypedTag],
    fallback: Origin,
) -> Origin {
    if targets.len() <= 1 {
        return fallback;
    }
    if targets.iter().all(|tag| attached.contains(tag)) {
        Origin::Inspector
    } else {
        Origin::Library
    }
}

trait RubberbandTarget: Clone + 'static {
    fn selection_is_empty(&self) -> bool;
    fn clear_selection(&self);
    fn is_readonly(&self) -> bool {
        false
    }
    fn begin_drag(&self, ctrl_mod: bool);
    fn update_drag(&self, rect: Rect, overlay: &gtk::Overlay);
    fn finish_drag(&self);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClickMods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl ClickMods {
    fn from_state(state: gdk::ModifierType) -> Self {
        Self {
            ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
            alt: state.contains(gdk::ModifierType::ALT_MASK),
            shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        }
    }
}

fn next_click_mode(
    current: ClickMode,
    focused: bool,
    cycle: &[ClickMode],
) -> ClickMode {
    if focused {
        return match current {
            ClickMode::Replace => ClickMode::Or,
            _ => ClickMode::Replace,
        };
    }
    if cycle.is_empty() {
        return ClickMode::Replace;
    }
    match cycle.iter().position(|mode| *mode == current) {
        Some(idx) => cycle[(idx + 1) % cycle.len()],
        None => cycle[0],
    }
}

fn effective_click_mode(
    base: ClickMode,
    focused: bool,
    ctrl: bool,
    alt: bool,
    prefs: &ClickModePrefs,
) -> ClickMode {
    if focused {
        if ctrl {
            return ClickMode::Or;
        }
        return match base {
            ClickMode::Or => ClickMode::Or,
            _ => ClickMode::Replace,
        };
    }
    if ctrl {
        prefs.ctrl
    } else if alt {
        prefs.alt
    } else {
        base
    }
}

fn click_mode_visual(
    mode: ClickMode,
    focused: bool,
) -> (&'static str, Option<&'static str>, &'static str) {
    match (mode, focused) {
        (ClickMode::Or, true) => (
            "|",
            Some("click-mode-or"),
            "クリック動作: 複数選択 (| / Ctrlで切替 / 右クリックで設定)",
        ),
        (ClickMode::Or, false) => (
            "|",
            Some("click-mode-or"),
            "クリック動作: OR 追加 (| / 右クリックで設定)",
        ),
        (ClickMode::And, false) => (
            "&",
            Some("click-mode-and"),
            "クリック動作: AND 追加 (& / 右クリックで設定)",
        ),
        (ClickMode::Diff, false) => (
            "-",
            Some("click-mode-diff"),
            "クリック動作: 差集合 (- / -:) (右クリックで設定)",
        ),
        (ClickMode::Nest, false) => (
            "&:",
            Some("click-mode-nest"),
            "クリック動作: ネスト (&: / Type専用 / 右クリックで設定)",
        ),
        (
            ClickMode::Replace
            | ClickMode::And
            | ClickMode::Diff
            | ClickMode::Nest,
            true,
        ) => (".", None, "クリック動作: 単一選択 (. / クリックで切替)"),
        (ClickMode::Replace, false) => {
            ("🡔", None, "クリック動作: 置換 (🡔 / 右クリックで設定)")
        }
    }
}

fn click_mode_key(mode: ClickMode) -> &'static str {
    match mode {
        ClickMode::Replace => "replace",
        ClickMode::Or => "or",
        ClickMode::And => "and",
        ClickMode::Diff => "diff",
        ClickMode::Nest => "nest",
    }
}

fn click_mode_menu_label(mode: ClickMode) -> &'static str {
    match mode {
        ClickMode::Replace => "🡔 置換",
        ClickMode::Or => "| OR",
        ClickMode::And => "& AND",
        ClickMode::Diff => "- 差集合",
        ClickMode::Nest => "&: ネスト",
    }
}

fn func_key(func: QueryFunc) -> &'static str {
    match func {
        QueryFunc::Id => "id",
        QueryFunc::Count => "count",
        QueryFunc::Sum => "sum",
        QueryFunc::Avg => "avg",
        QueryFunc::Max => "max",
        QueryFunc::Min => "min",
        QueryFunc::Eval => "q",
        QueryFunc::Paren => "paren",
    }
}

fn sync_click_button_visual(
    button: &gtk::Button,
    base: ClickMode,
    focused: bool,
    ctrl: bool,
    alt: bool,
    prefs: &ClickModePrefs,
) {
    let mode = effective_click_mode(base, focused, ctrl, alt, prefs);
    let (label, class, tip) = click_mode_visual(mode, focused);
    if mode == ClickMode::Replace && !focused {
        button.set_child(Some(&super::replace_arrow_icon(14)));
    } else {
        button.set_label(label);
    }
    button.set_tooltip_text(Some(tip));
    set_class(button, "click-mode-or", class == Some("click-mode-or"));
    set_class(button, "click-mode-and", class == Some("click-mode-and"));
    set_class(button, "click-mode-diff", class == Some("click-mode-diff"));
    set_class(button, "click-mode-nest", class == Some("click-mode-nest"));
}

fn sync_func_button_visual(button: &gtk::Button, func: QueryFunc) {
    if let Some(icon) = super::func_icon(func, 14) {
        button.set_child(Some(&icon));
    } else {
        button.set_label(func.button_label());
    }
    set_class(button, "func-mode-active", func != QueryFunc::Id);
    let tip = match func {
        QueryFunc::Id => {
            "関数: なし (左クリックで切替 / 右クリックで一覧 / タグドロップでラップ)"
                .to_string()
        }
        other => format!(
            "関数: {} (1回使用で id に戻る / ドラッグでブロックを囲む)",
            other.menu_label()
        ),
    };
    button.set_tooltip_text(Some(&tip));
}

fn sync_func_chip_labels(
    func: QueryFunc,
    tag_chips: &[ChipEntry],
    type_chips: &[TypeChipEntry],
) {
    for entry in tag_chips {
        let display = func.display_chip(&entry.base_display);
        let tip = func.display_chip(&entry.base_tooltip);
        entry.compact.set_display(&display, &tip);
    }
    for entry in type_chips {
        let base = type_chip_text(&entry.tag_type);
        let display = func.display_chip(&base);
        entry.widget.set_label(&display);
        entry.widget.set_tooltip_text(Some(&display));
    }
}

fn modifier_state_after_key(
    key: gdk::Key,
    state: gdk::ModifierType,
    pressed: bool,
) -> (bool, bool) {
    let mut ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let mut alt = state.contains(gdk::ModifierType::ALT_MASK);
    if matches!(key, gdk::Key::Control_L | gdk::Key::Control_R) {
        ctrl = pressed;
    }
    if matches!(
        key,
        gdk::Key::Alt_L | gdk::Key::Alt_R | gdk::Key::Meta_L | gdk::Key::Meta_R
    ) {
        alt = pressed;
    }
    (ctrl, alt)
}

fn chip_range<T: Clone + PartialEq>(
    ordered: &[T],
    anchor: Option<&T>,
    target: &T,
) -> Vec<T> {
    let Some(target_idx) = ordered.iter().position(|item| item == target)
    else {
        return vec![target.clone()];
    };
    let Some(anchor_idx) =
        anchor.and_then(|a| ordered.iter().position(|item| item == a))
    else {
        return vec![target.clone()];
    };
    let (lo, hi) = (anchor_idx.min(target_idx), anchor_idx.max(target_idx));
    ordered[lo..=hi].to_vec()
}

#[derive(Clone)]
struct TypeModeSync {
    type_mode: Rc<Cell<bool>>,
    manual_type_mode: Rc<Cell<bool>>,
    syncing: Rc<Cell<bool>>,
    type_toggle: gtk::ToggleButton,
    focus_active: Rc<Cell<bool>>,
    click_base: Rc<Cell<ClickMode>>,
    ctrl_held: Rc<Cell<bool>>,
    alt_held: Rc<Cell<bool>>,
    prefs: Rc<RefCell<ClickModePrefs>>,
    func: Rc<Cell<QueryFunc>>,
    click_button: gtk::Button,
    func_button: gtk::Button,
}

impl TypeModeSync {
    fn forced_type(&self) -> bool {
        if self.focus_active.get() {
            return false;
        }
        let eff = effective_click_mode(
            self.click_base.get(),
            false,
            self.ctrl_held.get(),
            self.alt_held.get(),
            &self.prefs.borrow(),
        );
        eff.requires_type() || self.func.get().requires_type()
    }

    fn sync(&self) {
        let desired = self.forced_type() || self.manual_type_mode.get();
        if self.type_toggle.is_active() != desired {
            self.syncing.set(true);
            self.type_toggle.set_active(desired);
            self.syncing.set(false);
        }
    }
}

#[derive(Clone)]
struct ClickModeState {
    base: Rc<Cell<ClickMode>>,
    ctrl_held: Rc<Cell<bool>>,
    alt_held: Rc<Cell<bool>>,
    prefs: Rc<RefCell<ClickModePrefs>>,
    focus_active: Rc<Cell<bool>>,
    preview_readonly: Rc<Cell<bool>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
    tag_sel: Rc<RefCell<TagSelection>>,
    type_sel: Rc<RefCell<TypeSelection>>,
    button: gtk::Button,
    clear_button: gtk::Button,
    type_sync: TypeModeSync,
    tx: Tx,
}

impl ClickModeState {
    fn current(&self, mods: ClickMods) -> ClickMode {
        effective_click_mode(
            self.base.get(),
            self.focus_active.get(),
            mods.ctrl,
            mods.alt,
            &self.prefs.borrow(),
        )
    }

    fn sync_visual(&self) {
        sync_click_button_visual(
            &self.button,
            self.base.get(),
            self.focus_active.get(),
            self.ctrl_held.get(),
            self.alt_held.get(),
            &self.prefs.borrow(),
        );
    }

    fn set_base(&self, mode: ClickMode) {
        self.base.set(mode);
        self.sync_visual();
        self.type_sync.sync();
    }

    fn apply_prefs(&self, prefs: ClickModePrefs) {
        let normalized = prefs.normalized();
        *self.prefs.borrow_mut() = normalized;
        self.sync_visual();
        self.type_sync.sync();
    }

    fn set_modifiers(&self, ctrl: bool, alt: bool) {
        self.ctrl_held.set(ctrl);
        self.alt_held.set(alt);
        self.sync_visual();
        self.type_sync.sync();
    }

    fn sync_clear(&self) {
        let readonly = self.preview_readonly.get();
        let focused = self.focus_active.get();
        let has_sel = !self.tag_sel.borrow().is_empty()
            || !self.type_sel.borrow().is_empty();
        let sensitive = if focused {
            !readonly && has_sel
        } else {
            !readonly && self.query_chips.borrow().active
        };
        let tip = if focused {
            "選択をクリア"
        } else {
            "クエリと選択をクリア"
        };
        self.clear_button.set_sensitive(sensitive);
        self.clear_button.set_tooltip_text(Some(tip));
    }
}

type NotifyCallback = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

#[derive(Clone)]
struct FuncModeState {
    func: Rc<Cell<QueryFunc>>,
    focus_active: Rc<Cell<bool>>,
    button: gtk::Button,
    type_sync: TypeModeSync,
    tag_chips: Rc<RefCell<Vec<ChipEntry>>>,
    type_chips: Rc<RefCell<Vec<TypeChipEntry>>>,
    on_change: NotifyCallback,
}

impl FuncModeState {
    fn current(&self) -> QueryFunc {
        self.func.get()
    }

    fn set_func(&self, func: QueryFunc) {
        if self.func.replace(func) == func {
            return;
        }
        sync_func_button_visual(&self.button, func);
        sync_func_chip_labels(
            func,
            &self.tag_chips.borrow(),
            &self.type_chips.borrow(),
        );
        self.type_sync.sync();
        if let Some(cb) = self.on_change.borrow().as_ref() {
            cb();
        }
    }

    fn consume_oneshot(&self) {
        if self.func.get() != QueryFunc::Id {
            self.set_func(QueryFunc::Id);
        }
    }

    fn sync_focus(&self) {
        let focused = self.focus_active.get();
        self.button.set_sensitive(!focused);
        if focused {
            self.consume_oneshot();
        }
    }
}

fn sync_cycle_checkbox_sensitivity(
    checks: &[(ClickMode, gtk::CheckButton)],
    cycle: &[ClickMode],
) {
    let lock_last = cycle.len() <= 1;
    for (mode, cb) in checks {
        let only_one = lock_last && cycle.contains(mode);
        cb.set_sensitive(!only_one);
    }
}

fn open_click_mode_menu(
    anchor: &gtk::Button,
    click_mode: &ClickModeState,
    ctx: &Ctx,
) {
    let focused = click_mode.focus_active.get();
    let grid = gtk::Grid::new();
    grid.set_widget_name("click-mode-menu-grid");
    grid.add_css_class("click-mode-menu-grid");
    grid.set_column_spacing(8);
    grid.set_row_spacing(4);

    for (col, title) in ["表示", "Ctrl", "Alt"].iter().enumerate() {
        let lbl = gtk::Label::new(Some(title));
        lbl.add_css_class("click-mode-menu-header");
        grid.attach(&lbl, col as i32, 0, 1, 1);
    }

    let prefs_now = click_mode.prefs.borrow().clone();
    let base_now = click_mode.base.get();
    let mut ctrl_group: Option<gtk::CheckButton> = None;
    let mut alt_group: Option<gtk::CheckButton> = None;
    let cycle_checks: Rc<RefCell<Vec<(ClickMode, gtk::CheckButton)>>> =
        Rc::default();

    for (idx, mode) in ClickMode::ALL.into_iter().enumerate() {
        let row = (idx + 1) as i32;
        let key = click_mode_key(mode);
        let allowed_in_focus =
            !focused || matches!(mode, ClickMode::Replace | ClickMode::Or);

        let cycle_cb = gtk::CheckButton::new();
        cycle_cb.set_widget_name(&format!("click-mode-cycle-{key}"));
        cycle_cb.set_halign(gtk::Align::Center);
        cycle_cb.set_active(prefs_now.cycle.contains(&mode));
        cycle_checks.borrow_mut().push((mode, cycle_cb.clone()));

        let ctrl_rb = gtk::CheckButton::new();
        ctrl_rb.set_widget_name(&format!("click-mode-ctrl-{key}"));
        ctrl_rb.set_halign(gtk::Align::Center);
        if let Some(group) = &ctrl_group {
            ctrl_rb.set_group(Some(group));
        } else {
            ctrl_group = Some(ctrl_rb.clone());
        }
        ctrl_rb.set_active(prefs_now.ctrl == mode);

        let alt_rb = gtk::CheckButton::new();
        alt_rb.set_widget_name(&format!("click-mode-alt-{key}"));
        alt_rb.set_halign(gtk::Align::Center);
        if let Some(group) = &alt_group {
            alt_rb.set_group(Some(group));
        } else {
            alt_group = Some(alt_rb.clone());
        }
        alt_rb.set_active(prefs_now.alt == mode);

        let name_btn = if mode == ClickMode::Replace {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            row.append(&super::replace_arrow_icon(14));
            row.append(&gtk::Label::new(Some("置換")));
            let btn = gtk::Button::new();
            btn.set_child(Some(&row));
            btn
        } else {
            gtk::Button::with_label(click_mode_menu_label(mode))
        };
        name_btn.set_widget_name(&format!("click-mode-name-{key}"));
        name_btn.add_css_class("flat");
        name_btn.set_halign(gtk::Align::Fill);
        if base_now == mode {
            name_btn.add_css_class("tag-chip-selected");
        }
        name_btn.set_sensitive(allowed_in_focus);
        let (cm_n, p_n) = (click_mode.clone(), ctx.panel.clone());
        name_btn.connect_clicked(move |_| {
            cm_n.set_base(mode);
            p_n.close();
        });

        let cm_ctrl = click_mode.clone();
        ctrl_rb.connect_toggled(move |rb| {
            if !rb.is_active() {
                return;
            }
            let mut next = cm_ctrl.prefs.borrow().clone();
            if next.ctrl != mode {
                next.ctrl = mode;
                cm_ctrl.apply_prefs(next.clone());
                cm_ctrl.tx.emit(Msg::UpdateClickModePrefs(next));
            }
        });

        let cm_alt = click_mode.clone();
        alt_rb.connect_toggled(move |rb| {
            if !rb.is_active() {
                return;
            }
            let mut next = cm_alt.prefs.borrow().clone();
            if next.alt != mode {
                next.alt = mode;
                cm_alt.apply_prefs(next.clone());
                cm_alt.tx.emit(Msg::UpdateClickModePrefs(next));
            }
        });

        grid.attach(&cycle_cb, 0, row, 1, 1);
        grid.attach(&ctrl_rb, 1, row, 1, 1);
        grid.attach(&alt_rb, 2, row, 1, 1);
        grid.attach(&name_btn, 3, row, 1, 1);
    }

    sync_cycle_checkbox_sensitivity(&cycle_checks.borrow(), &prefs_now.cycle);
    let checks_vec = cycle_checks.borrow().clone();
    for (mode, cb) in &checks_vec {
        let mode = *mode;
        let cm = click_mode.clone();
        let all_checks = checks_vec.clone();
        cb.connect_toggled(move |check| {
            let active = check.is_active();
            let mut next = cm.prefs.borrow().clone();
            if active {
                if !next.cycle.contains(&mode) {
                    next.cycle.push(mode);
                }
            } else {
                if next.cycle.len() <= 1 && next.cycle.contains(&mode) {
                    check.set_active(true);
                    return;
                }
                next.cycle.retain(|m| *m != mode);
            }
            let normalized = next.normalized();
            cm.apply_prefs(normalized.clone());
            sync_cycle_checkbox_sensitivity(&all_checks, &normalized.cycle);
            cm.tx.emit(Msg::UpdateClickModePrefs(normalized));
        });
    }

    ctx.panel
        .open(anchor, 0.0, f64::from(anchor.height()), &grid);
}

fn open_func_mode_menu(
    anchor: &gtk::Button,
    func_mode: &FuncModeState,
    ctx: &Ctx,
) {
    if func_mode.focus_active.get() {
        return;
    }
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
    menu.set_widget_name("func-mode-menu");
    let current = func_mode.current();
    for func in QueryFunc::ALL {
        let item = if let Some(row) = super::func_menu_content(func, 14) {
            let btn = gtk::Button::new();
            btn.set_child(Some(&row));
            btn
        } else {
            gtk::Button::with_label(func.menu_label())
        };
        item.set_widget_name(&format!("func-mode-item-{}", func_key(func)));
        item.add_css_class("flat");
        item.set_halign(gtk::Align::Fill);
        if func == current {
            item.add_css_class("tag-chip-selected");
        }
        let (fm, panel) = (func_mode.clone(), ctx.panel.clone());
        item.connect_clicked(move |_| {
            fm.set_func(func);
            panel.close();
        });
        menu.append(&item);
    }
    ctx.panel
        .open(anchor, 0.0, f64::from(anchor.height()), &menu);
}

trait ChipKind: Clone + PartialEq + 'static {
    fn expr(item: &Self) -> String;
    fn role_in(query: &QueryChipStates, item: &Self) -> Option<ChipQueryRole>;
    fn role_for(
        query: &QueryChipStates,
        func: QueryFunc,
        item: &Self,
    ) -> Option<ChipQueryRole>;
    fn or_items(query: &QueryChipStates) -> &[Self];
    fn set_or_items(query: &mut QueryChipStates, items: Vec<Self>);
    fn exact_in(filter: &TagFilter, item: &Self) -> bool;
    fn msg_selection_changed(items: Vec<Self>) -> Msg;
    fn msg_replace_query(items: Vec<Self>) -> Msg;
    fn msg_append_or(items: Vec<Self>) -> Msg;
    fn msg_append_and(items: Vec<Self>) -> Msg;
    fn msg_append_diff(items: Vec<Self>) -> Msg;
    fn msg_prepend_nest(items: Vec<Self>) -> Msg;
    fn msg_remove_or(item: Self) -> Msg;
    fn msg_remove_and(item: Self) -> Msg;
    fn msg_remove_diff(item: Self) -> Msg;
    fn msg_remove_nest(item: Self) -> Option<Msg>;
    fn msg_remove_func(role: ChipQueryRole, func: QueryFunc, item: Self)
        -> Msg;
}

impl ChipKind for TypedTag {
    fn expr(item: &Self) -> String {
        tag_text(item)
    }

    fn role_in(query: &QueryChipStates, item: &Self) -> Option<ChipQueryRole> {
        query.tag_role(item)
    }

    fn role_for(
        query: &QueryChipStates,
        func: QueryFunc,
        item: &Self,
    ) -> Option<ChipQueryRole> {
        query.tag_role_for(func, item)
    }

    fn or_items(query: &QueryChipStates) -> &[Self] {
        &query.or_tags
    }

    fn set_or_items(query: &mut QueryChipStates, items: Vec<Self>) {
        query.or_tags = items;
    }

    fn exact_in(filter: &TagFilter, item: &Self) -> bool {
        filter.is_exact_tag(item)
    }

    fn msg_selection_changed(items: Vec<Self>) -> Msg {
        Msg::TagSelectionChanged(items)
    }

    fn msg_replace_query(items: Vec<Self>) -> Msg {
        Msg::ReplaceQueryTags(items)
    }

    fn msg_append_or(items: Vec<Self>) -> Msg {
        Msg::AppendQueryOrTags(items)
    }

    fn msg_append_and(items: Vec<Self>) -> Msg {
        Msg::AppendQueryTags(items)
    }

    fn msg_append_diff(items: Vec<Self>) -> Msg {
        Msg::AppendQueryDiffTags(items)
    }

    fn msg_prepend_nest(items: Vec<Self>) -> Msg {
        Msg::AppendQueryTags(items)
    }

    fn msg_remove_or(item: Self) -> Msg {
        Msg::RemoveQueryOrTag(item)
    }

    fn msg_remove_and(item: Self) -> Msg {
        Msg::RemoveQueryAndTag(item)
    }

    fn msg_remove_diff(item: Self) -> Msg {
        Msg::RemoveQueryDiffTag(item)
    }

    fn msg_remove_nest(_item: Self) -> Option<Msg> {
        None
    }

    fn msg_remove_func(role: ChipQueryRole, func: QueryFunc, tag: Self) -> Msg {
        Msg::RemoveQueryFuncTag { role, func, tag }
    }
}

impl ChipKind for TagType {
    fn expr(item: &Self) -> String {
        format!("{item}:")
    }

    fn role_in(query: &QueryChipStates, item: &Self) -> Option<ChipQueryRole> {
        query.type_role(item)
    }

    fn role_for(
        query: &QueryChipStates,
        func: QueryFunc,
        item: &Self,
    ) -> Option<ChipQueryRole> {
        query.type_role_for(func, item)
    }

    fn or_items(query: &QueryChipStates) -> &[Self] {
        &query.or_types
    }

    fn set_or_items(query: &mut QueryChipStates, items: Vec<Self>) {
        query.or_types = items;
    }

    fn exact_in(filter: &TagFilter, item: &Self) -> bool {
        filter.is_exact_type(item)
    }

    fn msg_selection_changed(items: Vec<Self>) -> Msg {
        Msg::TypeSelectionChanged(items)
    }

    fn msg_replace_query(items: Vec<Self>) -> Msg {
        Msg::ReplaceQueryTypes(items)
    }

    fn msg_append_or(items: Vec<Self>) -> Msg {
        Msg::AppendQueryOrTypes(items)
    }

    fn msg_append_and(items: Vec<Self>) -> Msg {
        Msg::AppendQueryAndTypes(items)
    }

    fn msg_append_diff(items: Vec<Self>) -> Msg {
        Msg::AppendQueryDiffTypes(items)
    }

    fn msg_prepend_nest(items: Vec<Self>) -> Msg {
        Msg::PrependQueryNestTypes(items)
    }

    fn msg_remove_or(item: Self) -> Msg {
        Msg::RemoveQueryOrType(item)
    }

    fn msg_remove_and(item: Self) -> Msg {
        Msg::RemoveQueryAndType(item)
    }

    fn msg_remove_diff(item: Self) -> Msg {
        Msg::RemoveQueryDiffType(item)
    }

    fn msg_remove_nest(item: Self) -> Option<Msg> {
        Some(Msg::RemoveQueryNestType(item))
    }

    fn msg_remove_func(
        role: ChipQueryRole,
        func: QueryFunc,
        tag_type: Self,
    ) -> Msg {
        Msg::RemoveQueryFuncType {
            role,
            func,
            tag_type,
        }
    }
}

#[derive(Clone)]
struct SelectionController<K: ChipKind, C: SelectableChip<K>> {
    ctx: Ctx,
    selection: Rc<RefCell<ChipSelection<K>>>,
    anchor: Rc<RefCell<Option<K>>>,
    last_emitted: Rc<RefCell<Vec<K>>>,
    chips: Rc<RefCell<Vec<C>>>,
    focus_active: Rc<Cell<bool>>,
    preview_readonly: Rc<Cell<bool>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
    finder: Finder,
    click_mode: ClickModeState,
    func_mode: FuncModeState,
}

type TagSelectionController = SelectionController<TypedTag, ChipEntry>;
type TypeSelectionController = SelectionController<TagType, TypeChipEntry>;

impl<K: ChipKind, C: SelectableChip<K>> SelectionController<K, C> {
    fn sync_styles(&self) {
        let query = self.query_chips.borrow();
        let filter = self.finder.filter();
        let focused = self.focus_active.get();
        let func = if focused {
            QueryFunc::Id
        } else {
            self.func_mode.current()
        };
        let use_selection = func == QueryFunc::Id;
        sync_chip_classes(
            &*self.chips.borrow(),
            &self.selection.borrow(),
            focused,
            use_selection,
            |item| K::role_for(&query, func, item),
            |item| K::exact_in(&filter, item),
        );
        self.click_mode.sync_clear();
    }

    fn notify_selection(&self) {
        let items = self.selection.borrow().items().to_vec();
        if *self.last_emitted.borrow() != items {
            *self.last_emitted.borrow_mut() = items.clone();
            self.ctx.tx.emit(K::msg_selection_changed(items));
        }
    }

    fn commit_selection(&self) {
        if self.focus_active.get() {
            self.notify_selection();
            return;
        }
        let items = self.selection.borrow().items().to_vec();
        *self.last_emitted.borrow_mut() = items.clone();
        let mut next = QueryChipStates {
            active: !items.is_empty(),
            ..Default::default()
        };
        K::set_or_items(&mut next, items.clone());
        *self.query_chips.borrow_mut() = next;
        self.sync_styles();
        self.ctx.tx.emit(K::msg_replace_query(items));
    }

    fn apply_query_chips(&self) {
        let items = K::or_items(&self.query_chips.borrow()).to_vec();
        self.selection.borrow_mut().set_items(items.clone());
        *self.last_emitted.borrow_mut() = items;
        self.sync_styles();
    }

    fn clear_anchor(&self) {
        self.anchor.borrow_mut().take();
    }

    fn clear_focus_selection(&self) {
        self.clear_anchor();
        self.selection.borrow_mut().clear();
        self.last_emitted.borrow_mut().clear();
        self.sync_styles();
    }

    fn retain_visible(&self) {
        if !self.focus_active.get() {
            self.sync_styles();
            return;
        }
        let visible: Vec<K> = self
            .chips
            .borrow()
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        self.selection.borrow_mut().retain_in(&visible);
        self.sync_styles();
        self.notify_selection();
    }

    fn ordered_keys(&self) -> Vec<K> {
        self.chips
            .borrow()
            .iter()
            .filter(|entry| entry.widget().is_visible())
            .map(|entry| entry.key().clone())
            .collect()
    }

    fn add_items_to_selection(&self, added: &[K]) {
        let base = self.selection.borrow().items().to_vec();
        self.selection.borrow_mut().set_from_drag(&base, added);
        self.sync_styles();
    }

    fn apply_range(&self, range: Vec<K>, mode: ClickMode) {
        if self.focus_active.get() {
            if mode == ClickMode::Or {
                self.add_items_to_selection(&range);
            } else {
                self.selection.borrow_mut().set_items(range);
                self.sync_styles();
            }
            self.notify_selection();
            return;
        }
        match mode {
            ClickMode::Replace => {
                self.selection.borrow_mut().set_items(range);
                self.sync_styles();
                self.commit_selection();
            }
            ClickMode::Or => {
                let added: Vec<K> = {
                    let sel = self.selection.borrow();
                    range
                        .into_iter()
                        .filter(|item| !sel.contains(item))
                        .collect()
                };
                if !added.is_empty() {
                    self.add_items_to_selection(&added);
                    self.ctx.tx.emit(K::msg_append_or(added));
                }
            }
            ClickMode::And => {
                self.ctx.tx.emit(K::msg_append_and(range));
            }
            ClickMode::Diff => {
                self.ctx.tx.emit(K::msg_append_diff(range));
            }
            ClickMode::Nest => {
                self.ctx.tx.emit(K::msg_prepend_nest(range));
            }
        }
    }

    fn apply_func_click(&self, items: &[K], mode: ClickMode, func: QueryFunc) {
        let operands: Vec<String> =
            items.iter().map(|k| func.apply(&K::expr(k))).collect();
        if operands.is_empty() {
            return;
        }
        self.ctx.tx.emit(Msg::ApplyFuncQuery { mode, operands });
        self.func_mode.consume_oneshot();
    }

    fn handle_chip_click(&self, key: K, mods: ClickMods) {
        if self.preview_readonly.get() {
            return;
        }
        let focused = self.focus_active.get();
        let mode = self.click_mode.current(mods);
        let func = if focused {
            QueryFunc::Id
        } else {
            self.func_mode.current()
        };
        if mods.shift {
            let ordered = self.ordered_keys();
            let range =
                chip_range(&ordered, self.anchor.borrow().as_ref(), &key);
            if self.anchor.borrow().is_none() {
                *self.anchor.borrow_mut() = Some(key);
            }
            if func != QueryFunc::Id {
                self.apply_func_click(&range, mode, func);
            } else {
                self.apply_range(range, mode);
            }
            return;
        }
        if func != QueryFunc::Id {
            if self.try_remove_func_role(&key, func) {
                return;
            }
            *self.anchor.borrow_mut() = Some(key.clone());
            self.apply_func_click(&[key], mode, func);
            return;
        }
        if focused {
            if self.selection.borrow().contains(&key) {
                self.selection.borrow_mut().remove(&key);
                self.sync_styles();
                self.commit_selection();
                return;
            }
        } else if self.try_remove_active_role(&key) {
            return;
        }
        *self.anchor.borrow_mut() = Some(key.clone());
        match mode {
            ClickMode::Replace => {
                self.selection.borrow_mut().select_single(key);
                self.sync_styles();
                self.commit_selection();
            }
            ClickMode::Or => {
                self.add_items_to_selection(std::slice::from_ref(&key));
                if focused {
                    self.notify_selection();
                } else {
                    self.ctx.tx.emit(K::msg_append_or(vec![key]));
                }
            }
            ClickMode::And => {
                self.ctx.tx.emit(K::msg_append_and(vec![key]));
            }
            ClickMode::Diff => {
                self.ctx.tx.emit(K::msg_append_diff(vec![key]));
            }
            ClickMode::Nest => {
                self.ctx.tx.emit(K::msg_prepend_nest(vec![key]));
            }
        }
    }

    fn clear_selection(&self) {
        self.clear_anchor();
        self.selection.borrow_mut().clear();
        self.sync_styles();
        self.commit_selection();
    }

    fn try_remove_active_role(&self, key: &K) -> bool {
        let role = if self.selection.borrow().contains(key) {
            Some(ChipQueryRole::Or)
        } else {
            K::role_in(&self.query_chips.borrow(), key)
        };
        match role {
            Some(ChipQueryRole::Or) => {
                self.selection.borrow_mut().remove(key);
                self.sync_styles();
                if self.query_chips.borrow().has_non_or() {
                    self.ctx.tx.emit(K::msg_remove_or(key.clone()));
                } else {
                    self.commit_selection();
                }
                true
            }
            Some(ChipQueryRole::And) => {
                self.ctx.tx.emit(K::msg_remove_and(key.clone()));
                true
            }
            Some(ChipQueryRole::Not) => {
                self.ctx.tx.emit(K::msg_remove_diff(key.clone()));
                true
            }
            Some(ChipQueryRole::Nest) => {
                if let Some(msg) = K::msg_remove_nest(key.clone()) {
                    self.ctx.tx.emit(msg);
                }
                true
            }
            None => false,
        }
    }

    fn try_remove_func_role(&self, key: &K, func: QueryFunc) -> bool {
        let Some(role) = K::role_for(&self.query_chips.borrow(), func, key)
        else {
            return false;
        };
        self.ctx
            .tx
            .emit(K::msg_remove_func(role, func, key.clone()));
        self.func_mode.consume_oneshot();
        true
    }
}

fn finish_rubberband_selection<K: ChipKind, C: SelectableChip<K>>(
    ctrl: &SelectionController<K, C>,
    base: &[K],
) {
    if !ctrl.focus_active.get()
        && !base.is_empty()
        && ctrl.query_chips.borrow().has_non_or()
    {
        let added: Vec<K> = ctrl
            .selection
            .borrow()
            .items()
            .iter()
            .filter(|item| !base.contains(item))
            .cloned()
            .collect();
        if !added.is_empty() {
            ctrl.ctx.tx.emit(K::msg_append_or(added));
        }
        return;
    }
    ctrl.commit_selection();
}

#[derive(Clone)]
struct SideRubberband {
    type_mode: Rc<Cell<bool>>,
    preview_readonly: Rc<Cell<bool>>,
    tag_base: Rc<RefCell<Vec<TypedTag>>>,
    type_base: Rc<RefCell<Vec<TagType>>>,
    tag_ctrl: TagSelectionController,
    type_ctrl: TypeSelectionController,
}

impl RubberbandTarget for SideRubberband {
    fn selection_is_empty(&self) -> bool {
        if self.type_mode.get() {
            self.type_ctrl.selection.borrow().is_empty()
        } else {
            self.tag_ctrl.selection.borrow().is_empty()
        }
    }

    fn is_readonly(&self) -> bool {
        self.preview_readonly.get()
    }

    fn clear_selection(&self) {
        if self.type_mode.get() {
            self.type_ctrl.clear_selection();
        } else {
            self.tag_ctrl.clear_selection();
        }
    }

    fn begin_drag(&self, ctrl_mod: bool) {
        if self.type_mode.get() {
            let base = if ctrl_mod {
                self.type_ctrl.selection.borrow().items().to_vec()
            } else {
                Vec::new()
            };
            *self.type_base.borrow_mut() = base;
        } else {
            let base = if ctrl_mod {
                self.tag_ctrl.selection.borrow().items().to_vec()
            } else {
                Vec::new()
            };
            *self.tag_base.borrow_mut() = base;
        }
    }

    fn update_drag(&self, rect: Rect, overlay: &gtk::Overlay) {
        if self.type_mode.get() {
            let hits =
                drag_hits(&*self.type_ctrl.chips.borrow(), rect, overlay);
            self.type_ctrl
                .selection
                .borrow_mut()
                .set_from_drag(&self.type_base.borrow(), &hits);
            self.type_ctrl.sync_styles();
        } else {
            let hits = drag_hits(&*self.tag_ctrl.chips.borrow(), rect, overlay);
            self.tag_ctrl
                .selection
                .borrow_mut()
                .set_from_drag(&self.tag_base.borrow(), &hits);
            self.tag_ctrl.sync_styles();
        }
    }

    fn finish_drag(&self) {
        if self.type_mode.get() {
            finish_rubberband_selection(
                &self.type_ctrl,
                &self.type_base.borrow(),
            );
        } else {
            finish_rubberband_selection(
                &self.tag_ctrl,
                &self.tag_base.borrow(),
            );
        }
    }
}

fn is_interactive_target(
    picked: Option<gtk::Widget>,
    stop_at: &impl IsA<gtk::Widget>,
) -> bool {
    let Some(picked) = picked else {
        return false;
    };
    let orig = picked.clone();
    let stop = stop_at.as_ref();
    let mut cur = Some(picked);
    while let Some(node) = cur {
        let on_chip = node.has_css_class("tag-chip")
            || node.has_css_class("tag-chip-selected")
            || node.has_css_class("tag-chip-forbidden")
            || node.has_css_class("stack-chip")
            || node.is::<gtk::Button>()
            || node.css_name() == "scrollbar";
        if on_chip {
            return true;
        }
        if let Some(expander) = node.downcast_ref::<gtk::Expander>() {
            let in_body = expander
                .child()
                .is_some_and(|c| orig == c || orig.is_ancestor(&c));
            if !in_body {
                return true;
            }
        }
        if node == *stop {
            break;
        }
        cur = node.parent();
    }
    false
}

fn attach_rubberband<T: RubberbandTarget>(
    scroller: &gtk::ScrolledWindow,
    target: T,
) -> gtk::Overlay {
    let tab_overlay = gtk::Overlay::new();
    tab_overlay.set_vexpand(true);
    tab_overlay.set_child(Some(scroller));

    let rubberband = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    rubberband.add_css_class("rubberband-box");
    rubberband.set_halign(gtk::Align::Start);
    rubberband.set_valign(gtk::Align::Start);
    rubberband.set_can_target(false);
    rubberband.set_visible(false);
    tab_overlay.add_overlay(&rubberband);

    let just_dragged = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    let (sc_click, target_click, dragged_flag) =
        (scroller.clone(), target.clone(), just_dragged.clone());
    click.connect_released(move |gesture, _, x, y| {
        if target_click.is_readonly() {
            dragged_flag.set(false);
            return;
        }
        if dragged_flag.take() {
            return;
        }
        let picked = gesture
            .widget()
            .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
        if !is_interactive_target(picked, &sc_click)
            && !target_click.selection_is_empty()
        {
            target_click.clear_selection();
        }
    });
    scroller.add_controller(click);

    let drag = gtk::GestureDrag::new();
    let active = Rc::new(Cell::new(false));
    let moved = Rc::new(Cell::new(false));
    let start_pt = Rc::new(Cell::new((0.0_f32, 0.0_f32)));

    let (act_b, moved_b, start_b, just_b) = (
        active.clone(),
        moved.clone(),
        start_pt.clone(),
        just_dragged.clone(),
    );
    let (sc_b, ov_b, target_b) =
        (scroller.clone(), tab_overlay.clone(), target.clone());
    drag.connect_drag_begin(move |gesture, x, y| {
        just_b.set(false);
        moved_b.set(false);
        if target_b.is_readonly() {
            act_b.set(false);
            return;
        }
        let Some(widget) = gesture.widget() else {
            act_b.set(false);
            return;
        };
        let picked = widget.pick(x, y, gtk::PickFlags::DEFAULT);
        if is_interactive_target(picked, &sc_b) {
            act_b.set(false);
            return;
        }
        let at = graphene::Point::new(x as f32, y as f32);
        let pt = widget
            .compute_point(&ov_b, &at)
            .unwrap_or_else(graphene::Point::zero);
        start_b.set((pt.x(), pt.y()));
        let ctrl_mod = gesture
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK);
        target_b.begin_drag(ctrl_mod);
        act_b.set(true);
    });

    let (act_u, moved_u, start_u, just_u) =
        (active.clone(), moved.clone(), start_pt, just_dragged);
    let (ov_u, band_u, target_u) =
        (tab_overlay.clone(), rubberband.clone(), target.clone());
    drag.connect_drag_update(move |_, dx, dy| {
        if !act_u.get() || (dx.abs() <= 4.0 && dy.abs() <= 4.0) {
            return;
        }
        just_u.set(true);
        moved_u.set(true);
        let (sx, sy) = start_u.get();
        let (ex, ey) = (sx + dx as f32, sy + dy as f32);
        let rect = Rect {
            left: sx.min(ex),
            top: sy.min(ey),
            right: sx.max(ex),
            bottom: sy.max(ey),
        };
        band_u.set_margin_start((rect.left as i32).max(0));
        band_u.set_margin_top((rect.top as i32).max(0));
        band_u.set_size_request(
            (rect.right - rect.left).max(1.0) as i32,
            (rect.bottom - rect.top).max(1.0) as i32,
        );
        band_u.set_visible(true);
        target_u.update_drag(rect, &ov_u);
    });

    let (band_e, target_e) = (rubberband, target);
    drag.connect_drag_end(move |_, _, _| {
        let was_active = active.replace(false);
        let did_move = moved.replace(false);
        band_e.set_visible(false);
        if was_active && did_move {
            target_e.finish_drag();
        }
    });
    scroller.add_controller(drag);

    tab_overlay
}

fn tag_chip_label(text: &str, base_class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_max_width_chars(26);
    label.set_tooltip_text(Some(text));
    label.add_css_class(base_class);
    label
}

fn selectable_tag_chip(
    prefix: Option<&str>,
    label_text: &str,
    suffix: Option<&str>,
    full_display: &str,
    tooltip: &str,
    base_class: &'static str,
    tag: &TypedTag,
    origin: Origin,
    ctrl: &TagSelectionController,
    attached_keys: &Rc<RefCell<Vec<TypedTag>>>,
) -> CompactTagChip {
    let chip = CompactTagChip::new(
        prefix,
        label_text,
        suffix,
        full_display,
        tooltip,
        base_class,
    );
    let root = &chip.root;

    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
    let (captured, sel_press, tag_press, tx_press, ro_press) = (
        mods.clone(),
        ctrl.selection.clone(),
        tag.clone(),
        ctrl.ctx.tx.clone(),
        ctrl.preview_readonly.clone(),
    );
    click.connect_pressed(move |gesture, _, _, _| {
        captured.set(gesture.current_event_state());
        if ro_press.get() {
            return;
        }
        let targets = sel_press.borrow().drag_targets(&tag_press);
        tx_press.emit(Msg::StageTempTags(targets));
    });
    let (ctrl_c, tag_c) = (ctrl.clone(), tag.clone());
    click.connect_released(move |_, _, _, _| {
        ctrl_c.handle_chip_click(
            tag_c.clone(),
            ClickMods::from_state(mods.get()),
        );
    });
    root.add_controller(click);

    let (sel_drag, attached_drag, tag_drag, text_drag, func_drag, focus_drag) = (
        ctrl.selection.clone(),
        attached_keys.clone(),
        tag.clone(),
        format_tag_display(tag),
        ctrl.func_mode.clone(),
        ctrl.focus_active.clone(),
    );
    dnd::drag_source(root, move |_| {
        let targets = sel_drag.borrow().drag_targets(&tag_drag);
        let func = if focus_drag.get() {
            QueryFunc::Id
        } else {
            func_drag.current()
        };
        if func != QueryFunc::Id {
            let joined =
                targets.iter().map(tag_text).collect::<Vec<_>>().join(" | ");
            let expr = func.apply(&joined);
            let badge = func.display_chip(&joined);
            return Some((badge, dnd::provider(Payload::Operand(expr), &[])));
        }
        let eff_origin =
            resolve_drag_origin(&targets, &attached_drag.borrow(), origin);
        let (badge, payload) = match targets.as_slice() {
            [one] => (text_drag.clone(), Payload::Tag(one.clone(), eff_origin)),
            many => (
                format!("{} 件のタグ", many.len()),
                Payload::Tags(many.to_vec(), eff_origin),
            ),
        };
        Some((badge, dnd::provider(payload, &[])))
    });
    chip
}

const STAGE_BAR_HEIGHT: i32 = 42;
const STAGE_RESIZE_HANDLE_HEIGHT: i32 = 6;
const STAGE_RESIZE_HANDLE_MARGIN: i32 = 3;
const STAGE_EXPANDED_MIN_HEIGHT: i32 = 100;
const STAGE_CENTER_MIN_HEIGHT: i32 = 160;
const STAGE_EXPANDED_FALLBACK_HEIGHT: i32 = 160;
const STAGE_HOVER_UNMUTE_DISTANCE_PX: f64 = 3.0;

fn should_clear_stage_hover_mute(
    origin: Option<(f64, f64)>,
    pos: (f64, f64),
) -> bool {
    let Some((ox, oy)) = origin else {
        return false;
    };
    (pos.0 - ox).hypot(pos.1 - oy) > STAGE_HOVER_UNMUTE_DISTANCE_PX
}

fn stage_expanded_height(container_height: i32, requested: Option<i32>) -> i32 {
    const OVERHEAD: i32 = STAGE_BAR_HEIGHT
        + STAGE_RESIZE_HANDLE_HEIGHT
        + STAGE_RESIZE_HANDLE_MARGIN * 2;
    if container_height <= 0 {
        return requested.map_or(STAGE_EXPANDED_FALLBACK_HEIGHT, |height| {
            height.max(STAGE_EXPANDED_MIN_HEIGHT)
        });
    }
    let max_h = (container_height - STAGE_CENTER_MIN_HEIGHT - OVERHEAD)
        .max(STAGE_EXPANDED_MIN_HEIGHT);
    let raw = requested.unwrap_or(container_height / 2 - OVERHEAD);
    raw.clamp(STAGE_EXPANDED_MIN_HEIGHT, max_h)
}

fn dragged_stage_height(
    start_height: i32,
    dy: f64,
    container_height: i32,
) -> i32 {
    let target = start_height.saturating_sub(dy.round() as i32);
    stage_expanded_height(container_height, Some(target))
}

fn point_y_in_container(
    widget: &impl IsA<gtk::Widget>,
    container: &gtk::Widget,
    x: f64,
    y: f64,
) -> f64 {
    let pt = graphene::Point::new(x as f32, y as f32);
    widget
        .compute_point(container, &pt)
        .map_or(y, |mapped| f64::from(mapped.y()))
}

struct StageChipView {
    button: gtk::Button,
    full_label: gtk::Label,
    compact_box: Option<gtk::Box>,
    slot: CompactSlot,
}

impl StageChipView {
    fn set_compacted(&self, compact: bool) {
        let Some(compact_box) = &self.compact_box else {
            return;
        };
        let show_full = !compact;
        if self.full_label.is_visible() != show_full {
            self.full_label.set_visible(show_full);
        }
        if compact_box.is_visible() != compact {
            compact_box.set_visible(compact);
        }
    }
}

struct StagePane {
    ctx: Ctx,
    root: gtk::Box,
    collapsed_sep: gtk::Separator,
    resize_handle: gtk::Box,
    toggle: gtk::Button,
    collapsed_scroll: gtk::ScrolledWindow,
    chips: gtk::Box,
    collapsed_chips: RefCell<Vec<StageChipView>>,
    last_collapsed_width: Cell<i32>,
    search_box: gtk::Box,
    search_entry: gtk::Entry,
    search_clear: gtk::Button,
    expanded_box: gtk::Box,
    expanded_scroll: gtk::ScrolledWindow,
    expanded_content: gtk::Box,
    expanded_chips: RefCell<Vec<StageChipView>>,
    last_expanded_width: Cell<i32>,
    expanded: Cell<bool>,
    dragging: Rc<Cell<bool>>,
    container: RefCell<Option<gtk::Widget>>,
    expanded_height: Cell<Option<i32>>,
    shown: RefCell<Option<StageShelf>>,
    seen_boost: Cell<Option<(StageId, u64)>>,
    hover_muted: Cell<bool>,
    pointer_pos: Cell<Option<(f64, f64)>>,
    mute_origin: Cell<Option<(f64, f64)>>,
}

impl StagePane {
    fn new(ctx: &Ctx) -> Rc<Self> {
        let tx = &ctx.tx;
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("stage-pane");
        root.set_vexpand(false);

        let collapsed_sep = gtk::Separator::new(gtk::Orientation::Horizontal);
        collapsed_sep.set_widget_name("stage-collapsed-separator");

        let resize_handle = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        resize_handle.set_widget_name("stage-resize-handle");
        resize_handle.add_css_class("stage-resize-handle");
        resize_handle.set_size_request(-1, STAGE_RESIZE_HANDLE_HEIGHT);
        resize_handle.set_margin_top(STAGE_RESIZE_HANDLE_MARGIN);
        resize_handle.set_margin_bottom(STAGE_RESIZE_HANDLE_MARGIN);
        resize_handle.set_vexpand(false);
        resize_handle.set_cursor_from_name(Some("ns-resize"));
        resize_handle.set_visible(false);
        let grip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        grip.add_css_class("stage-resize-grip");
        grip.set_hexpand(true);
        grip.set_halign(gtk::Align::Center);
        grip.set_valign(gtk::Align::Center);
        resize_handle.append(&grip);

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.set_size_request(-1, STAGE_BAR_HEIGHT);
        bar.set_margin_start(6);
        bar.set_margin_end(4);

        let toggle = gtk::Button::from_icon_name("go-up-symbolic");
        toggle.set_widget_name("stage-toggle");
        toggle.add_css_class("flat");
        toggle.set_valign(gtk::Align::Center);
        toggle.set_tooltip_text(Some("仮置きを展開"));

        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        chips.set_valign(gtk::Align::Center);
        let collapsed_scroll = gtk::ScrolledWindow::new();
        collapsed_scroll
            .set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        collapsed_scroll.set_hexpand(true);
        collapsed_scroll.set_propagate_natural_height(true);
        collapsed_scroll.set_child(Some(&chips));
        collapsed_scroll.set_widget_name("stage-collapsed-scroll");

        let search_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        search_box.add_css_class("stage-search-box");
        search_box.set_hexpand(true);
        search_box.set_valign(gtk::Align::Center);
        search_box.set_visible(false);
        let lens = gtk::Image::from_icon_name("system-search-symbolic");
        lens.add_css_class("finder-lens");
        let search_entry = gtk::Entry::new();
        search_entry.set_widget_name("stage-search");
        search_entry.set_placeholder_text(Some("仮置きを絞り込み..."));
        search_entry.set_has_frame(false);
        search_entry.set_hexpand(true);
        let search_clear = gtk::Button::from_icon_name("edit-clear-symbolic");
        search_clear.add_css_class("flat");
        search_clear.add_css_class("compact-pill-btn");
        search_clear.set_tooltip_text(Some("入力を消す"));
        search_clear.set_opacity(0.0);
        search_clear.set_sensitive(false);
        search_box.append(&lens);
        search_box.append(&search_entry);
        search_box.append(&search_clear);

        bar.append(&toggle);
        bar.append(&collapsed_scroll);
        bar.append(&search_box);

        let expanded_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        expanded_box.set_widget_name("stage-expanded");
        expanded_box.set_vexpand(false);
        expanded_box.set_visible(false);
        expanded_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let expanded_content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        expanded_content.set_margin_top(6);
        expanded_content.set_margin_bottom(6);
        expanded_content.set_margin_start(8);
        expanded_content.set_margin_end(8);
        let expanded_scroll = scrolled(&expanded_content, false);
        expanded_box.append(&expanded_scroll);

        root.append(&collapsed_sep);
        root.append(&resize_handle);
        root.append(&bar);
        root.append(&expanded_box);
        dnd::drop_target(&root, tx, || Zone::Stage);

        let pane = Rc::new(Self {
            ctx: ctx.clone(),
            root,
            collapsed_sep,
            resize_handle,
            toggle,
            collapsed_scroll,
            chips,
            collapsed_chips: RefCell::default(),
            last_collapsed_width: Cell::new(0),
            search_box,
            search_entry,
            search_clear,
            expanded_box,
            expanded_scroll,
            expanded_content,
            expanded_chips: RefCell::default(),
            last_expanded_width: Cell::new(0),
            expanded: Cell::new(false),
            dragging: Rc::new(Cell::new(false)),
            container: RefCell::default(),
            expanded_height: Cell::new(None),
            shown: RefCell::default(),
            seen_boost: Cell::new(None),
            hover_muted: Cell::new(false),
            pointer_pos: Cell::new(None),
            mute_origin: Cell::new(None),
        });
        pane.wire_controls();
        pane
    }

    fn wire_resize_drag(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let state = Rc::new(Cell::new(None::<(i32, f64)>));

        let (pane_b, state_b) = (self.clone(), state.clone());
        drag.connect_drag_begin(move |gesture, x, y| {
            let guard = pane_b.container.borrow();
            let (Some(handle), Some(container)) =
                (gesture.widget(), guard.as_ref())
            else {
                state_b.set(None);
                return;
            };
            let start_h =
                pane_b.expanded_box.height().max(STAGE_EXPANDED_MIN_HEIGHT);
            let start_y = point_y_in_container(&handle, container, x, y);
            state_b.set(Some((start_h, start_y)));
        });

        let (pane_u, state_u) = (self.clone(), state.clone());
        drag.connect_drag_update(move |gesture, dx, dy| {
            let Some((start_h, start_y)) = state_u.get() else {
                return;
            };
            let guard = pane_u.container.borrow();
            let (Some(handle), Some(container)) =
                (gesture.widget(), guard.as_ref())
            else {
                return;
            };
            let (sx, sy) = gesture.start_point().unwrap_or((0.0, 0.0));
            let cur_y =
                point_y_in_container(&handle, container, sx + dx, sy + dy);
            let next = dragged_stage_height(
                start_h,
                cur_y - start_y,
                container.height(),
            );
            pane_u.expanded_height.set(Some(next));
            pane_u.expanded_box.set_size_request(-1, next);
        });

        drag.connect_drag_end(move |_, _, _| state.set(None));
        self.resize_handle.add_controller(drag);
    }

    fn set_hover_muted(&self, muted: bool) {
        self.hover_muted.set(muted);
        self.mute_origin
            .set(if muted { self.pointer_pos.get() } else { None });
        set_class(&self.root, "stage-hover-muted", muted);
    }

    fn wire_hover_mute(self: &Rc<Self>) {
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);

        let pane_enter = self.clone();
        motion.connect_enter(move |_, x, y| {
            pane_enter.pointer_pos.set(Some((x, y)));
            if pane_enter.hover_muted.get()
                && pane_enter.mute_origin.get().is_none()
            {
                pane_enter.mute_origin.set(Some((x, y)));
            }
        });

        let pane_move = self.clone();
        motion.connect_motion(move |_, x, y| {
            let pos = (x, y);
            pane_move.pointer_pos.set(Some(pos));
            if !pane_move.hover_muted.get() {
                return;
            }
            if pane_move.mute_origin.get().is_none() {
                pane_move.mute_origin.set(Some(pos));
            } else if should_clear_stage_hover_mute(
                pane_move.mute_origin.get(),
                pos,
            ) {
                pane_move.set_hover_muted(false);
            }
        });

        let pane_leave = self.clone();
        motion.connect_leave(move |_| {
            pane_leave.pointer_pos.set(None);
            pane_leave.set_hover_muted(false);
        });

        self.root.add_controller(motion);
    }

    fn wire_controls(self: &Rc<Self>) {
        self.wire_resize_drag();
        self.wire_hover_mute();
        let pane_toggle = self.clone();
        self.toggle
            .connect_clicked(move |_| pane_toggle.toggle_expanded());

        let pane_search = self.clone();
        self.search_entry
            .connect_changed(move |_| pane_search.render_expanded(None));

        let pane_resize = self.clone();
        let pane_page = self.clone();
        let collapsed_hadj = self.collapsed_scroll.hadjustment();
        collapsed_hadj.connect_changed(move |_| {
            pane_resize.sync_collapsed_visibility(false)
        });
        collapsed_hadj.connect_notify_local(Some("page-size"), move |_, _| {
            pane_page.sync_collapsed_visibility(false)
        });

        let pane_exp = self.clone();
        self.expanded_scroll.hadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                pane_exp.sync_expanded_compaction(false);
            },
        );

        let entry_clear = self.search_entry.clone();
        self.search_clear.connect_clicked(move |_| {
            entry_clear.set_text("");
        });

        let keys = gtk::EventControllerKey::new();
        let entry_esc = self.search_entry.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape && !entry_esc.text().is_empty() {
                entry_esc.set_text("");
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.search_entry.add_controller(keys);
    }

    fn bind_container(&self, container: &impl IsA<gtk::Widget>) {
        self.container.replace(Some(container.upcast_ref().clone()));
    }

    fn sync_collapsed_visibility(&self, force: bool) {
        if self.expanded.get() {
            return;
        }
        let avail = self.collapsed_scroll.width();
        if !force && avail == self.last_collapsed_width.get() {
            return;
        }
        if !force && avail <= 0 {
            return;
        }
        self.last_collapsed_width.set(avail);
        let chips = self.collapsed_chips.borrow();
        let slots: Vec<CompactSlot> = chips.iter().map(|v| v.slot).collect();
        let compacted = plan_label_compaction(&slots, 6, avail);
        let mut widths = Vec::with_capacity(chips.len());
        for (view, &compact) in chips.iter().zip(&compacted) {
            view.set_compacted(compact);
            widths.push(if compact {
                view.slot.compact_width
            } else {
                view.slot.full_width
            });
        }
        let shown = visible_stage_chip_count(&widths, 6, avail);
        for (idx, view) in chips.iter().enumerate() {
            let visible = idx < shown;
            if view.button.is_visible() != visible {
                view.button.set_visible(visible);
            }
        }
    }

    fn sync_expanded_compaction(&self, force: bool) {
        if !self.expanded.get() {
            return;
        }
        let width = self.expanded_scroll.width();
        if width <= 0 || (!force && width == self.last_expanded_width.get()) {
            return;
        }
        self.last_expanded_width.set(width);
        let max_w = (width - 28).max(1);
        for view in self.expanded_chips.borrow().iter() {
            view.set_compacted(should_compact_single(view.slot, max_w));
        }
    }

    fn toggle_expanded(self: &Rc<Self>) {
        let next = !self.expanded.get();
        self.expanded.set(next);
        self.ctx.panel.close_inside(&self.root);
        self.toggle.set_icon_name(if next {
            "go-down-symbolic"
        } else {
            "go-up-symbolic"
        });
        self.toggle.set_tooltip_text(Some(if next {
            "仮置きを折りたたむ"
        } else {
            "仮置きを展開"
        }));
        self.collapsed_sep.set_visible(!next);
        self.resize_handle.set_visible(next);
        self.collapsed_scroll.set_visible(!next);
        self.search_box.set_visible(next);
        self.expanded_box.set_visible(next);
        if next {
            self.render_expanded(None);
            let container_h =
                self.container.borrow().as_ref().map_or(0, |c| c.height());
            let height =
                stage_expanded_height(container_h, self.expanded_height.get());
            self.expanded_height.set(Some(height));
            self.expanded_box.set_size_request(-1, height);
        } else {
            self.expanded_box.set_size_request(-1, -1);
            let pane = self.clone();
            glib::idle_add_local_once(move || {
                pane.sync_collapsed_visibility(true)
            });
        }
    }

    fn build_chip(
        &self,
        entry: &StageEntry,
        is_temp: bool,
        glow: bool,
    ) -> StageChipView {
        let full_text = entry.staged.text();
        let placed = gtk::Button::new();
        placed.set_tooltip_text(Some(&entry.staged.tooltip()));
        let label = gtk::Label::new(Some(&full_text));
        let compact_parts = entry.staged.compact_parts();
        let mut label_chars = 0usize;
        let mut always_compact = false;
        let compact_box =
            if let Some((prefix, lbl_text, suffix)) = compact_parts {
                label_chars = lbl_text.chars().count();
                always_compact = prefix
                    .as_deref()
                    .is_some_and(|p| is_always_icon_label(p, &lbl_text));
                let cbox = gtk::Box::new(gtk::Orientation::Horizontal, 3);
                cbox.set_valign(gtk::Align::Center);
                if let Some(prefix) = &prefix {
                    cbox.append(&gtk::Label::new(Some(prefix)));
                }
                cbox.append(&label_identicon_widget(&lbl_text));
                if let Some(suffix) = &suffix {
                    cbox.append(&gtk::Label::new(Some(suffix)));
                }
                cbox.set_visible(false);
                Some(cbox)
            } else {
                None
            };
        if !is_temp || entry.staged.is_stack() || compact_box.is_some() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            if !is_temp {
                let pin = gtk::Image::from_icon_name("view-pin-symbolic");
                pin.set_pixel_size(12);
                pin.add_css_class("stage-pin-icon");
                pin.set_widget_name("stage-pin-icon");
                row.append(&pin);
            }
            if entry.staged.is_stack() {
                row.append(&stack_icon_widget(18));
            }
            row.append(&label);
            if let Some(cbox) = &compact_box {
                row.append(cbox);
            }
            placed.set_child(Some(&row));
        } else {
            placed.set_child(Some(&label));
        }
        if entry.staged.is_stack() {
            placed.add_css_class("stack-chip");
        } else {
            placed.add_css_class("tag-chip");
        }
        on_click(&placed, &self.ctx.tx, Msg::StagedClicked(entry.id));

        let payload = entry.staged.payload(entry.id);
        if is_temp {
            let rank_class = stage_temp_rank_class(entry.rank);
            placed.add_css_class("stage-temp");
            placed.add_css_class(rank_class);
            if glow {
                placed.add_css_class("stage-rank-boost");
                let btn_fade = placed.clone();
                glib::timeout_add_local_once(
                    Duration::from_millis(220),
                    move || {
                        btn_fade.remove_css_class("stage-rank-boost");
                    },
                );
            }
            let (btn_ref, dragging_b, tx_b, id) = (
                placed.clone(),
                self.dragging.clone(),
                self.ctx.tx.clone(),
                entry.id,
            );
            let (dragging_e, tx_e) =
                (self.dragging.clone(), self.ctx.tx.clone());
            dnd::stage_drag_source(
                &placed,
                payload.clone(),
                &full_text,
                move || {
                    btn_ref.remove_css_class("stage-temp");
                    btn_ref.remove_css_class("stage-rank-boost");
                    btn_ref.remove_css_class(rank_class);
                    btn_ref.add_css_class("stage-pinned");
                    dragging_b.set(true);
                    tx_b.emit(Msg::PromoteStage(id));
                },
                move || {
                    dragging_e.set(false);
                    tx_e.emit(Msg::Refresh);
                },
            );
        } else {
            placed.add_css_class("stage-pinned");
            dnd::chip_source(&placed, payload.clone(), &full_text);
        }

        let entry_id = entry.id;
        let show_as_item = match &entry.staged {
            Staged::Tags(tags) => tags_definition_query(tags),
            Staged::Types(types) => types_definition_query(types),
            Staged::Items(_) => None,
        };
        let copy_text = match &entry.staged {
            Staged::Tags(tags) => format_tags_for_clipboard(tags),
            _ => None,
        };
        context_menu(&placed, &self.ctx, move |panel, tx| {
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
            if is_temp {
                let pin = Msg::ToggleStagePin(entry_id);
                let delete = Msg::Dropped(payload.clone(), Zone::Trash);
                menu.append(&panel.button("固定する", tx, pin));
                menu.append(&panel.button("削除", tx, delete));
            } else {
                let unpin = Msg::ToggleStagePin(entry_id);
                menu.append(&panel.button("固定解除", tx, unpin));
            }
            if let Some(query) = &show_as_item {
                let btn = panel.button(
                    "アイテムとして表示",
                    tx,
                    Msg::SetQuery(query.clone()),
                );
                if !is_temp {
                    on_click(&btn, tx, Msg::DemoteStage(entry_id));
                }
                menu.append(&btn);
            }
            if let Some(copy) = &copy_text {
                menu.append(&panel.button(
                    "コピー",
                    tx,
                    Msg::CopyText(copy.clone()),
                ));
            }
            Some(menu)
        });
        let slot = if let Some(cbox) = &compact_box {
            label.set_visible(true);
            cbox.set_visible(false);
            let (_, full_width, _, _) =
                placed.measure(gtk::Orientation::Horizontal, -1);
            label.set_visible(false);
            cbox.set_visible(true);
            let (_, compact_width, _, _) =
                placed.measure(gtk::Orientation::Horizontal, -1);
            label.set_visible(!always_compact);
            cbox.set_visible(always_compact);
            CompactSlot {
                full_width,
                compact_width,
                label_chars,
                compactable: true,
                always_compact,
            }
        } else {
            let (_, full_width, _, _) =
                placed.measure(gtk::Orientation::Horizontal, -1);
            CompactSlot {
                full_width,
                compact_width: full_width,
                label_chars: 0,
                compactable: false,
                always_compact: false,
            }
        };
        StageChipView {
            button: placed,
            full_label: label,
            compact_box,
            slot,
        }
    }

    fn render_collapsed(
        self: &Rc<Self>,
        shelf: &StageShelf,
        boost_id: Option<StageId>,
    ) {
        clear(&self.chips);
        let mut views = Vec::new();
        for entry in shelf.explicit() {
            let view = self.build_chip(entry, false, false);
            self.chips.append(&view.button);
            views.push(view);
        }
        for entry in shelf
            .temp()
            .iter()
            .filter(|entry| is_collapsed_stage_visible(entry.rank))
        {
            let glow = boost_id == Some(entry.id);
            let view = self.build_chip(entry, true, glow);
            self.chips.append(&view.button);
            views.push(view);
        }
        self.collapsed_chips.replace(views);
        self.sync_collapsed_visibility(true);
        let pane = self.clone();
        glib::idle_add_local_once(move || pane.sync_collapsed_visibility(true));
    }

    fn expanded_section(
        &self,
        title: &str,
        entries: &[(&StageEntry, bool)],
        boost_id: Option<StageId>,
        out: &mut Vec<StageChipView>,
    ) {
        let heading = gtk::Label::new(Some(title));
        heading.add_css_class("stage-section-label");
        heading.set_halign(gtk::Align::Start);
        self.expanded_content.append(&heading);

        let flow = gtk::FlowBox::new();
        flow.set_selection_mode(gtk::SelectionMode::None);
        flow.set_max_children_per_line(12);
        flow.set_row_spacing(6);
        flow.set_column_spacing(6);
        flow.set_halign(gtk::Align::Fill);
        for (entry, is_temp) in entries {
            let glow = *is_temp && boost_id == Some(entry.id);
            let view = self.build_chip(entry, *is_temp, glow);
            flow.insert(&view.button, -1);
            out.push(view);
        }
        self.expanded_content.append(&flow);
    }

    fn render_expanded(self: &Rc<Self>, boost_id: Option<StageId>) {
        let query = self.search_entry.text().to_string();
        let has_query = !query.trim().is_empty();
        self.search_clear
            .set_opacity(if has_query { 1.0 } else { 0.0 });
        self.search_clear.set_sensitive(has_query);

        clear(&self.expanded_content);
        self.expanded_chips.borrow_mut().clear();
        let guard = self.shown.borrow();
        let Some(shelf) = guard.as_ref() else {
            return;
        };
        let explicit: Vec<(&StageEntry, bool)> = shelf
            .explicit()
            .iter()
            .filter(|e| e.staged.matches_filter(&query))
            .map(|e| (e, false))
            .collect();
        let temp: Vec<(&StageEntry, bool)> = shelf
            .temp()
            .iter()
            .filter(|e| e.staged.matches_filter(&query))
            .map(|e| (e, true))
            .collect();
        if explicit.is_empty() && temp.is_empty() {
            let msg = if has_query {
                "該当する項目がありません"
            } else {
                "仮置き・一時配置はありません"
            };
            let empty = gtk::Label::new(Some(msg));
            empty.set_halign(gtk::Align::Start);
            empty.set_opacity(0.65);
            self.expanded_content.append(&empty);
            return;
        }
        let mut views = Vec::new();
        if !explicit.is_empty() {
            let title = format!("仮置き ({})", explicit.len());
            self.expanded_section(&title, &explicit, boost_id, &mut views);
        }
        if !temp.is_empty() {
            let title =
                format!("一時配置 ({}) — ドラッグで仮置きへ昇格", temp.len());
            self.expanded_section(&title, &temp, boost_id, &mut views);
        }
        self.expanded_chips.replace(views);
        self.sync_expanded_compaction(true);
        let pane = self.clone();
        glib::idle_add_local_once(move || {
            pane.sync_expanded_compaction(true);
        });
    }

    fn show(self: &Rc<Self>, shelf: &StageShelf) {
        if self.dragging.get() {
            return;
        }
        if self.shown.borrow().as_ref() == Some(shelf) {
            return;
        }
        self.shown.replace(Some(shelf.clone()));
        let next_boost = shelf.last_boosted();
        let boost_id = next_boost
            .filter(|boost| Some(*boost) != self.seen_boost.get())
            .map(|(id, _)| id);
        self.seen_boost.set(next_boost);
        if boost_id.is_some() {
            self.set_hover_muted(true);
        }
        self.ctx.panel.close_inside(&self.root);
        self.render_collapsed(shelf, boost_id);
        if self.expanded.get() {
            self.render_expanded(boost_id);
        }
    }
}

struct AddButton {
    button: gtk::Button,
    wanted: Rc<RefCell<String>>,
    shown: RefCell<(String, u64)>,
}

impl AddButton {
    fn new(
        widget_name: &str,
        tooltip: &str,
        kind: SideAddKind,
        tx: &Tx,
    ) -> Self {
        let button = gtk::Button::new();
        button.set_widget_name(widget_name);
        button.add_css_class("tag-chip");
        button.set_halign(gtk::Align::Start);
        button.set_tooltip_text(Some(tooltip));
        button.set_visible(false);
        let wanted = Rc::new(RefCell::new(String::new()));
        let (adding, text_ref) = (tx.clone(), wanted.clone());
        button.connect_clicked(move |_| {
            let text = text_ref.borrow().clone();
            adding.emit(Msg::SideAdd(kind, text));
        });
        Self {
            button,
            wanted,
            shown: RefCell::new((String::new(), u64::MAX)),
        }
    }

    fn set_state(&self, text: &str, visible: bool) {
        self.button.set_visible(visible);
        self.button.set_label(&format!("+ ({text})"));
        *self.wanted.borrow_mut() = text.to_string();
    }

    fn update(&self, text: &str, epoch: u64, show: impl FnOnce(&str) -> bool) {
        let key = (text.to_string(), epoch);
        if replaced(&self.shown, key) {
            self.set_state(text, show(text));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CutKind {
    Types(Vec<TagType>),
    Operand(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CutEntry {
    id: u64,
    kind: CutKind,
}

fn cut_type_label(types: &[TagType]) -> String {
    match types {
        [] => String::new(),
        [only] => type_chip_text(only),
        [first, rest @ ..] => format!("{first}: (+{})", rest.len()),
    }
}

fn cut_type_tooltip(types: &[TagType]) -> String {
    types
        .iter()
        .map(type_chip_text)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(PartialEq)]
enum ShownAttached {
    Empty,
    Tags(usize, Vec<(TypedTag, usize)>),
    Types(usize, Vec<TypeEntry>),
}

impl Default for ShownAttached {
    fn default() -> Self {
        Self::Empty
    }
}

pub struct Side {
    pub inspector: gtk::Box,
    pub stage: gtk::Box,
    ctx: Ctx,
    type_mode: Rc<Cell<bool>>,
    #[cfg_attr(not(test), allow(dead_code))]
    type_toggle: gtk::ToggleButton,
    click_mode: ClickModeState,
    func_mode: FuncModeState,
    trash: gtk::Button,
    cut_type_box: gtk::Box,
    cut_types_flow: WrapBox,
    cut_types: RefCell<Vec<CutEntry>>,
    next_cut_id: Cell<u64>,
    filter_box: gtk::Box,
    filter_heading: gtk::Label,
    selected_tag_overlay: gtk::Overlay,
    selected_tag_box: gtk::Box,
    selected_tag_section: gtk::Expander,
    attached_collapse: AttachedCollapseState,
    attached: WrapBox,
    attached_chips: RefCell<Vec<ChipEntry>>,
    attached_keys: Rc<RefCell<Vec<TypedTag>>>,
    create_attach: AddButton,
    attached_type_chips: RefCell<Vec<TypeChipEntry>>,
    attached_type_keys: RefCell<Vec<TagType>>,
    finder: Finder,
    create_tag: AddButton,
    create_type: AddButton,
    tags: Listing,
    system: Listing,
    system_section: gtk::Expander,
    shown_attached: RefCell<ShownAttached>,
    last_inspector: RefCell<(usize, Vec<(TypedTag, usize)>)>,
    epoch: Cell<u64>,
    tags_scroll: gtk::ScrolledWindow,
    tags_width: Rc<Cell<i32>>,
    focus_active: Rc<Cell<bool>>,
    preview_readonly: Rc<Cell<bool>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
    tag_ctrl: TagSelectionController,
    type_ctrl: TypeSelectionController,
    stage_pane: Rc<StagePane>,
}

fn sync_type_toggle_icon(btn: &gtk::ToggleButton, active: bool) {
    if btn.has_css_class("side-type-scissors") {
        return;
    }
    if let Some(stack) = btn.child().and_downcast::<gtk::Stack>() {
        let name = if active { "icon-on" } else { "icon-off" };
        stack.set_visible_child_name(name);
    }
}

fn build_type_toggle_button(ctx: &Ctx) -> gtk::ToggleButton {
    let btn = gtk::ToggleButton::new();
    btn.set_widget_name("side-type-toggle");
    btn.add_css_class("side-type-toggle");
    btn.add_css_class("flat");
    btn.set_tooltip_text(Some(
        "Type 表示に切り替え (ドラッグ中にドロップで Type 切り取り)",
    ));

    let stack = gtk::Stack::new();
    stack.set_hhomogeneous(true);
    stack.set_vhomogeneous(true);
    stack.set_transition_type(gtk::StackTransitionType::None);

    let icon_off = super::resource_icon_image(
        "typedtag-type-outline-symbolic.svg",
        "type-toggle-icon-off",
        22,
    );
    stack.add_named(&icon_off, Some("icon-off"));

    let icon_on = super::resource_icon_image(
        "typedtag-type-symbolic.svg",
        "type-toggle-icon-on",
        22,
    );
    stack.add_named(&icon_on, Some("icon-on"));

    let scissors = gtk::Image::from_icon_name("edit-cut-symbolic");
    scissors.set_widget_name("type-toggle-scissors");
    scissors.set_pixel_size(14);
    stack.add_named(&scissors, Some("scissors"));
    stack.set_visible_child_name("icon-off");
    btn.set_child(Some(&stack));

    dnd::drop_target(&btn, &ctx.tx, || Zone::SideTypeTab);

    let weak_btn = btn.downgrade();
    let weak_stack = stack.downgrade();
    dnd::on_active_drag_changed(move |payload| {
        let (Some(b), Some(s)) = (weak_btn.upgrade(), weak_stack.upgrade())
        else {
            return false;
        };
        let cut = payload.is_some_and(|p| dnd::extract_cut_types(p).is_some());
        let child = if cut {
            "scissors"
        } else if b.is_active() {
            "icon-on"
        } else {
            "icon-off"
        };
        s.set_visible_child_name(child);
        set_class(&b, "side-type-scissors", cut);
        true
    });

    btn
}

fn wire_type_toggle(
    btn: &gtk::ToggleButton,
    ctx: &Ctx,
    type_sync: &TypeModeSync,
    tag_ctrl: &TagSelectionController,
    type_ctrl: &TypeSelectionController,
) {
    let tx = ctx.tx.clone();
    let ts = type_sync.clone();
    let t_ctrl = tag_ctrl.clone();
    let k_ctrl = type_ctrl.clone();
    btn.connect_toggled(move |b| {
        let active = b.is_active();
        if !ts.syncing.get() {
            if !active && ts.forced_type() {
                if ts.click_base.get().requires_type() {
                    ts.click_base.set(ClickMode::Replace);
                    sync_click_button_visual(
                        &ts.click_button,
                        ClickMode::Replace,
                        false,
                        false,
                        false,
                        &ts.prefs.borrow(),
                    );
                }
                if ts.func.get().requires_type() {
                    ts.func.set(QueryFunc::Id);
                    sync_func_button_visual(&ts.func_button, QueryFunc::Id);
                    sync_func_chip_labels(
                        QueryFunc::Id,
                        &t_ctrl.chips.borrow(),
                        &k_ctrl.chips.borrow(),
                    );
                    t_ctrl.sync_styles();
                    k_ctrl.sync_styles();
                }
            }
            ts.manual_type_mode.set(active);
        }
        if ts.type_mode.replace(active) == active {
            return;
        }
        set_class(b, "side-type-active", active);
        sync_type_toggle_icon(b, active);
        if t_ctrl.focus_active.get() {
            t_ctrl.clear_selection();
            k_ctrl.clear_selection();
        }
        tx.emit(Msg::Refresh);
    });
}

fn build_func_button_widget() -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_widget_name("side-func-mode");
    btn.add_css_class("flat");
    btn.add_css_class("side-func-mode");
    btn.set_valign(gtk::Align::Center);
    sync_func_button_visual(&btn, QueryFunc::Id);
    btn
}

fn wire_func_button(func_mode: &FuncModeState, ctx: &Ctx) {
    let btn = &func_mode.button;
    let fm_drop = func_mode.func.clone();
    dnd::drop_target(btn, &ctx.tx, move || Zone::SideFuncButton(fm_drop.get()));
    let weak_btn = btn.downgrade();
    let fm_ready = func_mode.func.clone();
    dnd::on_active_drag_changed(move |payload| {
        let Some(b) = weak_btn.upgrade() else {
            return false;
        };
        let zone = Zone::SideFuncButton(fm_ready.get());
        let ready = payload.is_some_and(|p| {
            dnd::can_accept_drop(p, &zone, dnd::is_focus_active())
        });
        set_class(&b, "func-drop-ready", ready);
        true
    });

    let fm_click = func_mode.clone();
    btn.connect_clicked(move |_| {
        if fm_click.focus_active.get() {
            return;
        }
        fm_click.set_func(fm_click.current().next());
    });

    let right = gtk::GestureClick::new();
    right.set_button(gdk::BUTTON_SECONDARY);
    let (fm_menu, ctx_menu) = (func_mode.clone(), ctx.clone());
    right.connect_pressed(move |gesture, _, _, _| {
        if fm_menu.focus_active.get() {
            return;
        }
        gesture.set_state(gtk::EventSequenceState::Claimed);
        open_func_mode_menu(&fm_menu.button, &fm_menu, &ctx_menu);
    });
    btn.add_controller(right);

    let (fm_drag, focus_drag) =
        (func_mode.func.clone(), func_mode.focus_active.clone());
    dnd::drag_source(btn, move |_| {
        if focus_drag.get() {
            return None;
        }
        let func = fm_drag.get();
        if func == QueryFunc::Id {
            return None;
        }
        let label = func.button_label().to_string();
        Some((label, dnd::provider(Payload::Func(func), &[])))
    });
}

fn apply_trash_drag_state(
    btn: &gtk::Button,
    forbidden: &gtk::Image,
    payload: Option<&Payload>,
    focused: bool,
) {
    let accepted =
        payload.map(|p| dnd::can_accept_drop(p, &Zone::Trash, focused));
    set_class(btn, "trash-drop-ready", accepted == Some(true));
    set_class(btn, "trash-drop-forbidden", accepted == Some(false));
    forbidden.set_visible(accepted == Some(false));
}

fn build_trash_button(tx: &Tx) -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_widget_name("side-trash-button");
    btn.add_css_class("side-trash-button");
    btn.set_valign(gtk::Align::Center);
    btn.set_tooltip_text(Some("ゴミ箱 (D&Dで削除 / クリックで選択削除)"));

    let icon = gtk::Image::from_icon_name("user-trash-symbolic");
    icon.set_widget_name("trash-base-icon");
    icon.add_css_class("trash-base-icon");
    icon.set_pixel_size(16);

    let forbidden = gtk::Image::from_icon_name("action-unavailable-symbolic");
    forbidden.set_widget_name("trash-forbidden-icon");
    forbidden.add_css_class("trash-forbidden-icon");
    forbidden.set_pixel_size(22);
    forbidden.set_halign(gtk::Align::Center);
    forbidden.set_valign(gtk::Align::Center);
    forbidden.set_can_target(false);
    forbidden.set_visible(false);

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&icon));
    overlay.add_overlay(&forbidden);
    overlay.set_measure_overlay(&forbidden, false);
    btn.set_child(Some(&overlay));

    on_click(&btn, tx, Msg::ToggleTrash);
    dnd::drop_target(&btn, tx, || Zone::Trash);

    let weak_btn = btn.downgrade();
    let weak_forbidden = forbidden.downgrade();
    dnd::on_active_drag_changed(move |payload| {
        let (Some(b), Some(f)) = (weak_btn.upgrade(), weak_forbidden.upgrade())
        else {
            return false;
        };
        apply_trash_drag_state(&b, &f, payload, dnd::is_focus_active());
        true
    });

    btn
}

fn wire_clear_button(
    btn: &gtk::Button,
    tag_ctrl: &TagSelectionController,
    type_ctrl: &TypeSelectionController,
    click_mode: &ClickModeState,
) {
    let (t_ctrl, k_ctrl, cm) =
        (tag_ctrl.clone(), type_ctrl.clone(), click_mode.clone());
    btn.connect_clicked(move |_| {
        if t_ctrl.preview_readonly.get() {
            return;
        }
        if t_ctrl.focus_active.get() {
            t_ctrl.clear_selection();
            k_ctrl.clear_selection();
            return;
        }
        t_ctrl.clear_focus_selection();
        k_ctrl.clear_focus_selection();
        *t_ctrl.query_chips.borrow_mut() = QueryChipStates::default();
        cm.sync_clear();
        t_ctrl.ctx.tx.emit(Msg::ClearSideQuery);
    });
}

fn selected_tags_heading(
    targets: usize,
    shown: usize,
    total: usize,
    filtered: bool,
) -> String {
    if filtered {
        format!("対象: {targets} 件・{shown}/{total} タグ (絞込中)")
    } else {
        format!("対象: {targets} 件・{shown} タグ (灰色は編集不可)")
    }
}

fn selected_types_heading(
    targets: usize,
    shown: usize,
    total: usize,
    filtered: bool,
) -> String {
    if filtered {
        format!("対象: {targets} 件・{shown}/{total} Type (絞込中)")
    } else {
        format!("対象: {targets} 件・{shown} Type")
    }
}

fn filter_heading_text(raw: &str, filter: &TagFilter) -> Option<String> {
    if filter.is_empty() {
        return None;
    }
    Some(format!("絞り込み中: {}", raw.trim()))
}

impl Side {
    pub fn new(ctx: &Ctx) -> Self {
        let tx = &ctx.tx;
        let attached = chip_wrap();
        attached.set_margin_top(6);
        let selected_tag_section = gtk::Expander::new(None);
        selected_tag_section.set_widget_name("selected-tags-expander");
        selected_tag_section.set_expanded(true);
        selected_tag_section.set_child(Some(&attached));
        let create_attach = AddButton::new(
            "side-add-attach",
            "選択アイテムへ付与",
            SideAddKind::Attach,
            tx,
        );
        let selected_tag_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        selected_tag_box.set_widget_name("selected-tags-frame");
        selected_tag_box.add_css_class("selected-tags-frame");
        selected_tag_box.set_visible(false);
        selected_tag_box.append(&create_attach.button);
        selected_tag_box.append(&selected_tag_section);
        dnd::drop_target(&selected_tag_box, tx, || Zone::SideSelected);

        let attached_toggle_btn = gtk::Button::new();
        attached_toggle_btn.set_widget_name("selected-tags-toggle");
        attached_toggle_btn.add_css_class("selected-tags-toggle");
        attached_toggle_btn.set_halign(gtk::Align::Center);
        attached_toggle_btn.set_valign(gtk::Align::End);
        attached_toggle_btn.set_visible(false);

        let selected_tag_overlay = gtk::Overlay::new();
        selected_tag_overlay.set_visible(false);
        selected_tag_overlay.set_child(Some(&selected_tag_box));
        selected_tag_overlay.add_overlay(&attached_toggle_btn);
        selected_tag_overlay.set_measure_overlay(&attached_toggle_btn, false);

        let cut_types_flow = chip_wrap();
        let cut_heading =
            gtk::Label::new(Some("切り取り (ドラッグ / クリックで使用)"));
        cut_heading.add_css_class("stage-section-label");
        cut_heading.set_halign(gtk::Align::Start);
        let cut_type_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        cut_type_box.set_widget_name("cut-types-frame");
        cut_type_box.add_css_class("cut-types-frame");
        cut_type_box.set_visible(false);
        cut_type_box.append(&cut_heading);
        cut_type_box.append(&cut_types_flow);

        let tags = Listing::new(ctx, TagList::User);
        let system = Listing::new(ctx, TagList::System);
        let system_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        system_box.append(&system.flow);
        system_box.append(&system.more);
        let system_section = gtk::Expander::new(Some("システム"));
        system_section.set_widget_name("system-tags-expander");
        system_section.set_child(Some(&system_box));
        // Expand before connecting notify so construction avoids extra emit.
        system_section.set_expanded(true);
        let opened = tx.clone();
        system_section.connect_expanded_notify(move |section| {
            if section.is_expanded() {
                opened.emit(Msg::MoreTags(TagList::SystemOpened));
            }
        });
        let finder = Finder::new(tx);
        let create_tag = AddButton::new(
            "side-add-tag",
            "新しいタグを作成",
            SideAddKind::CreateTag,
            tx,
        );
        let create_type = AddButton::new(
            "side-add-type",
            "新しい Type を作成",
            SideAddKind::CreateType,
            tx,
        );

        let focus_active = Rc::new(Cell::new(false));
        let preview_readonly = Rc::new(Cell::new(false));
        let query_chips = Rc::new(RefCell::new(QueryChipStates::default()));
        let tag_sel = Rc::new(RefCell::new(TagSelection::default()));
        let type_sel = Rc::new(RefCell::new(TypeSelection::default()));
        let attached_keys = Rc::new(RefCell::new(Vec::new()));

        let type_mode = Rc::new(Cell::new(false));
        let manual_type_mode = Rc::new(Cell::new(false));
        let syncing_type = Rc::new(Cell::new(false));
        let type_toggle = build_type_toggle_button(ctx);
        type_toggle.set_valign(gtk::Align::Center);

        let click_mode_btn = gtk::Button::new();
        click_mode_btn.set_widget_name("side-click-mode");
        click_mode_btn.add_css_class("flat");
        click_mode_btn.add_css_class("side-click-mode");
        click_mode_btn.set_valign(gtk::Align::Center);

        let func_mode_btn = build_func_button_widget();

        let clear_btn = gtk::Button::from_icon_name("edit-clear-symbolic");
        clear_btn.set_widget_name("side-clear-button");
        clear_btn.add_css_class("flat");
        clear_btn.add_css_class("side-clear-button");
        clear_btn.set_valign(gtk::Align::Center);

        let click_base = Rc::new(Cell::new(ClickMode::Replace));
        let ctrl_held = Rc::new(Cell::new(false));
        let alt_held = Rc::new(Cell::new(false));
        let click_prefs = Rc::new(RefCell::new(ClickModePrefs::default()));
        let active_func = Rc::new(Cell::new(QueryFunc::Id));
        let tag_chips: Rc<RefCell<Vec<ChipEntry>>> = Rc::default();
        let type_chips: Rc<RefCell<Vec<TypeChipEntry>>> = Rc::default();

        let type_sync = TypeModeSync {
            type_mode: type_mode.clone(),
            manual_type_mode,
            syncing: syncing_type,
            type_toggle: type_toggle.clone(),
            focus_active: focus_active.clone(),
            click_base: click_base.clone(),
            ctrl_held: ctrl_held.clone(),
            alt_held: alt_held.clone(),
            prefs: click_prefs.clone(),
            func: active_func.clone(),
            click_button: click_mode_btn.clone(),
            func_button: func_mode_btn.clone(),
        };

        let click_mode = ClickModeState {
            base: click_base,
            ctrl_held,
            alt_held,
            prefs: click_prefs,
            focus_active: focus_active.clone(),
            preview_readonly: preview_readonly.clone(),
            query_chips: query_chips.clone(),
            tag_sel: tag_sel.clone(),
            type_sel: type_sel.clone(),
            button: click_mode_btn.clone(),
            clear_button: clear_btn.clone(),
            type_sync: type_sync.clone(),
            tx: tx.clone(),
        };
        click_mode.sync_visual();
        click_mode.sync_clear();

        let func_mode = FuncModeState {
            func: active_func,
            focus_active: focus_active.clone(),
            button: func_mode_btn.clone(),
            type_sync: type_sync.clone(),
            tag_chips: tag_chips.clone(),
            type_chips: type_chips.clone(),
            on_change: Rc::default(),
        };
        wire_func_button(&func_mode, ctx);

        let mode_click = click_mode.clone();
        click_mode_btn.connect_clicked(move |_| {
            let next = {
                let prefs = mode_click.prefs.borrow();
                next_click_mode(
                    mode_click.base.get(),
                    mode_click.focus_active.get(),
                    &prefs.cycle,
                )
            };
            mode_click.set_base(next);
        });
        let right_mode = gtk::GestureClick::new();
        right_mode.set_button(gdk::BUTTON_SECONDARY);
        let (cm_menu, ctx_cm_menu) = (click_mode.clone(), ctx.clone());
        right_mode.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            open_click_mode_menu(&cm_menu.button, &cm_menu, &ctx_cm_menu);
        });
        click_mode_btn.add_controller(right_mode);

        let tag_ctrl = TagSelectionController {
            ctx: ctx.clone(),
            selection: tag_sel,
            anchor: Rc::default(),
            last_emitted: Rc::default(),
            chips: tag_chips,
            focus_active: focus_active.clone(),
            preview_readonly: preview_readonly.clone(),
            query_chips: query_chips.clone(),
            finder: finder.clone(),
            click_mode: click_mode.clone(),
            func_mode: func_mode.clone(),
        };
        let type_ctrl = TypeSelectionController {
            ctx: ctx.clone(),
            selection: type_sel,
            anchor: Rc::default(),
            last_emitted: Rc::default(),
            chips: type_chips,
            focus_active: focus_active.clone(),
            preview_readonly: preview_readonly.clone(),
            query_chips: query_chips.clone(),
            finder: finder.clone(),
            click_mode: click_mode.clone(),
            func_mode: func_mode.clone(),
        };
        wire_clear_button(&clear_btn, &tag_ctrl, &type_ctrl, &click_mode);
        wire_type_toggle(&type_toggle, ctx, &type_sync, &tag_ctrl, &type_ctrl);
        {
            let (t_cb, k_cb) = (tag_ctrl.clone(), type_ctrl.clone());
            *func_mode.on_change.borrow_mut() = Some(Rc::new(move || {
                t_cb.sync_styles();
                k_cb.sync_styles();
            }));
        }

        let trash = build_trash_button(tx);

        let filter_heading = gtk::Label::new(None);
        filter_heading.set_widget_name("side-filter-heading");
        filter_heading.add_css_class("filter-results-heading");
        filter_heading.set_halign(gtk::Align::Start);
        filter_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        filter_heading.set_visible(false);

        let header_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        header_spacer.set_hexpand(true);
        let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        header_row.append(&type_toggle);
        header_row.append(&click_mode_btn);
        header_row.append(&func_mode_btn);
        header_row.append(&clear_btn);
        header_row.append(&filter_heading);
        header_row.append(&header_spacer);
        header_row.append(&trash);

        let filter_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        filter_box.set_widget_name("side-filter-frame");
        filter_box.append(&header_row);
        filter_box.append(&selected_tag_overlay);
        filter_box.append(&create_tag.button);
        filter_box.append(&create_type.button);
        filter_box.append(&tags.flow);
        filter_box.append(&tags.more);
        filter_box.append(&system_section);

        let tags_scroll =
            page(&[cut_type_box.upcast_ref(), filter_box.upcast_ref()]);
        load_at_bottom(&tags_scroll, ctx, TagList::Bottom);

        let tags_page = attach_rubberband(
            &tags_scroll,
            SideRubberband {
                type_mode: type_mode.clone(),
                preview_readonly: preview_readonly.clone(),
                tag_base: Rc::default(),
                type_base: Rc::default(),
                tag_ctrl: tag_ctrl.clone(),
                type_ctrl: type_ctrl.clone(),
            },
        );
        let tags_width = Rc::new(Cell::new(0));
        wire_wrap_compaction(&tags_scroll, &tag_ctrl.chips, &tags_width);
        let attached_collapse = AttachedCollapseState {
            tags_scroll: tags_scroll.clone(),
            selected_tag_box: selected_tag_box.clone(),
            selected_tag_section: selected_tag_section.clone(),
            create_attach_btn: create_attach.button.clone(),
            attached: attached.clone(),
            toggle_btn: attached_toggle_btn.clone(),
            expanded: Rc::new(Cell::new(false)),
        };
        let collapse_btn = attached_collapse.clone();
        attached_toggle_btn.connect_clicked(move |_| {
            collapse_btn.expanded.set(!collapse_btn.expanded.get());
            collapse_btn.sync();
        });
        let collapse_h = attached_collapse.clone();
        tags_scroll.hadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                collapse_h.sync();
            },
        );
        let collapse_v = attached_collapse.clone();
        tags_scroll.vadjustment().connect_notify_local(
            Some("page-size"),
            move |_, _| {
                collapse_v.sync();
            },
        );
        let (sc_exp, ch_exp, lw_exp, collapse_exp) = (
            tags_scroll.clone(),
            tag_ctrl.chips.clone(),
            tags_width.clone(),
            attached_collapse.clone(),
        );
        selected_tag_section.connect_expanded_notify(move |section| {
            if section.is_expanded() {
                sync_wrap_compaction(&sc_exp, &ch_exp.borrow(), &lw_exp, true);
            }
            collapse_exp.sync();
        });

        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 6);
        inspector.set_size_request(280, -1);
        inspector.set_margin_start(12);
        finder.root.set_margin_top(6);
        inspector.append(&finder.root);
        inspector.append(&tags_page);
        dnd::drop_target(&inspector, tx, || Zone::Side);

        let unfocus = gtk::GestureClick::new();
        unfocus.set_button(0);
        unfocus.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (f_input, f_root) =
            (finder.input.entry.clone(), finder.root.clone());
        unfocus.connect_pressed(move |gesture, _, x, y| {
            if !finder_has_focus(&f_input) {
                return;
            }
            let picked = gesture
                .widget()
                .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
            if should_clear_finder_focus(picked.as_ref(), &f_input) {
                clear_window_focus(&f_root);
            }
        });
        inspector.add_controller(unfocus);

        let stage_pane = StagePane::new(ctx);
        Self {
            inspector,
            stage: stage_pane.root.clone(),
            ctx: ctx.clone(),
            type_mode,
            type_toggle,
            click_mode,
            func_mode,
            trash,
            cut_type_box,
            cut_types_flow,
            cut_types: RefCell::default(),
            next_cut_id: Cell::new(0),
            filter_box,
            filter_heading,
            selected_tag_overlay,
            selected_tag_box,
            selected_tag_section,
            attached_collapse,
            attached,
            attached_chips: RefCell::default(),
            attached_keys,
            create_attach,
            attached_type_chips: RefCell::default(),
            attached_type_keys: RefCell::default(),
            finder,
            create_tag,
            create_type,
            tags,
            system,
            system_section,
            shown_attached: RefCell::default(),
            last_inspector: RefCell::default(),
            epoch: Cell::new(0),
            tags_scroll,
            tags_width,
            focus_active,
            preview_readonly,
            query_chips,
            tag_ctrl,
            type_ctrl,
            stage_pane,
        }
    }

    pub fn bind_modifier_keys(&self, window: &impl IsA<gtk::Widget>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let state_mod = self.click_mode.clone();
        keys.connect_modifiers(move |_, mods| {
            state_mod.set_modifiers(
                mods.contains(gdk::ModifierType::CONTROL_MASK),
                mods.contains(gdk::ModifierType::ALT_MASK),
            );
            glib::Propagation::Proceed
        });
        let state_press = self.click_mode.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            let (ctrl, alt) = modifier_state_after_key(key, mods, true);
            state_press.set_modifiers(ctrl, alt);
            glib::Propagation::Proceed
        });
        let state_rel = self.click_mode.clone();
        keys.connect_key_released(move |_, key, _, mods| {
            let (ctrl, alt) = modifier_state_after_key(key, mods, false);
            state_rel.set_modifiers(ctrl, alt);
        });
        window.add_controller(keys);
        if let Some(win) = window.dynamic_cast_ref::<gtk::Window>() {
            let state_act = self.click_mode.clone();
            win.connect_is_active_notify(move |w| {
                if !w.is_active() {
                    state_act.set_modifiers(false, false);
                }
            });
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focus_active.get()
    }

    pub fn set_preview_readonly(&self, readonly: bool) {
        dnd::set_drag_blocked(readonly);
        set_class(&self.inspector, "side-preview-readonly", readonly);
        if self.preview_readonly.replace(readonly) == readonly {
            return;
        }
        if readonly {
            self.tag_ctrl.clear_focus_selection();
            self.type_ctrl.clear_focus_selection();
        }
        self.func_mode
            .button
            .set_sensitive(!readonly && !self.focus_active.get());
        self.refresh_inspector_view();
        self.click_mode.sync_clear();
    }

    pub fn set_focused(&self, focused: bool) {
        dnd::set_focus_active(focused);
        if self.focus_active.replace(focused) == focused {
            return;
        }
        self.click_mode.base.set(ClickMode::Replace);
        self.func_mode.sync_focus();
        self.func_mode
            .button
            .set_sensitive(!focused && !self.preview_readonly.get());
        self.tag_ctrl.clear_anchor();
        self.type_ctrl.clear_anchor();
        if focused {
            self.tag_ctrl.clear_focus_selection();
            self.type_ctrl.clear_focus_selection();
        } else {
            self.selected_tag_section.set_expanded(true);
            self.attached_collapse.collapse();
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        }
        self.click_mode.sync_visual();
        self.click_mode.type_sync.sync();
        self.click_mode.sync_clear();
    }

    pub fn apply_click_mode_prefs(&self, prefs: ClickModePrefs) {
        self.click_mode.apply_prefs(prefs);
    }

    pub fn current_func(&self) -> QueryFunc {
        self.func_mode.current()
    }

    pub fn consume_func_oneshot(&self) {
        self.func_mode.consume_oneshot();
    }

    pub fn sync_query_chips(&self, states: &QueryChipStates) {
        *self.query_chips.borrow_mut() = states.clone();
        if !self.focus_active.get() {
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        } else {
            self.click_mode.sync_clear();
        }
    }

    pub fn bind_stage_container(&self, container: &impl IsA<gtk::Widget>) {
        self.stage_pane.bind_container(container);
    }

    #[cfg(test)]
    pub(crate) fn is_stage_expanded(&self) -> bool {
        self.stage_pane.expanded.get()
    }

    #[cfg(test)]
    pub fn tab(&self) -> SideTab {
        if self.type_mode.get() {
            SideTab::Types
        } else {
            SideTab::Tags
        }
    }

    pub fn has_tag_selection(&self) -> bool {
        !self.tag_ctrl.selection.borrow().is_empty()
    }

    pub fn clear_tag_selection(&self) {
        self.tag_ctrl.clear_selection();
    }

    pub fn has_type_selection(&self) -> bool {
        !self.type_ctrl.selection.borrow().is_empty()
    }

    pub fn clear_type_selection(&self) {
        self.type_ctrl.clear_selection();
    }

    pub fn clear_finder(&self) {
        self.finder.reset();
    }

    #[cfg(test)]
    pub fn has_finder_filter(&self) -> bool {
        self.finder.has_any_filter()
    }

    pub fn is_finder_pinned(&self) -> bool {
        self.finder.is_pinned()
    }

    #[cfg(test)]
    pub(crate) fn set_finder_pinned(&self, pinned: bool) {
        self.finder.set_pinned(pinned);
    }

    pub fn clear_finder_if_unpinned(&self) -> bool {
        if !self.is_finder_pinned() && self.finder.has_any_filter() {
            self.finder.reset_quiet();
            self.refresh_inspector_view();
            return true;
        }
        false
    }

    fn sync_filter_frames(&self) {
        let raw = self.finder.raw_text();
        let heading = filter_heading_text(&raw, &self.finder.filter());
        set_class(&self.filter_box, "filter-results-frame", heading.is_some());
        self.filter_heading.set_visible(heading.is_some());
        if let Some(text) = heading {
            self.filter_heading.set_text(&text);
        }
    }

    fn show_create_buttons(
        &self,
        attached: &[(TypedTag, usize)],
        targets: usize,
        epoch: u64,
    ) {
        if self.preview_readonly.get() {
            self.create_attach.set_state("", false);
            self.create_tag.update("", epoch, |_| false);
            self.create_type.update("", epoch, |_| false);
            return;
        }
        let raw = self.finder.raw_text();
        if !self.type_mode.get() {
            let wanted_tag = if raw.contains(':') { raw.as_str() } else { "" };
            let can_attach = can_attach_wanted(wanted_tag, attached, targets);
            self.create_attach.set_state(wanted_tag, can_attach);
            self.create_tag.update(wanted_tag, epoch, |text| {
                definable_tag(text)
                    .is_ok_and(|tag| !self.ctx.db.knows_tag(&tag))
            });
            self.create_type.update("", epoch, |_| false);
        } else {
            self.create_attach.set_state("", false);
            self.create_tag.update("", epoch, |_| false);
            let wanted_type = match raw.split_once(':') {
                Some((k, l)) if l.trim().is_empty() => k.trim(),
                Some(_) => "",
                None => raw.trim(),
            };
            self.create_type.update(wanted_type, epoch, |text| {
                definable_type(text)
                    .is_ok_and(|kind| !self.ctx.db.knows_type(&kind))
            });
        }
    }

    fn attached_chip(&self, tag: &TypedTag, count: usize, of: usize) {
        let tag_type = tag.tag_type();
        let editable = is_editable(&tag_type) && can_untag(&tag_type);
        let prefix = format!("{tag_type}:");
        let label_text = format_tag_label(tag);
        let display = format_tag_display(tag);
        let suffix = (count < of).then(|| format!(" ({count}/{of})"));
        let text = match &suffix {
            Some(tail) => format!("{display}{tail}"),
            None => display,
        };
        let base_class = match editable {
            true => "tag-chip",
            false => "tag-chip-forbidden",
        };
        let func = if self.focus_active.get() {
            QueryFunc::Id
        } else {
            self.func_mode.current()
        };
        let shown_text = func.display_chip(&text);
        let attached = selectable_tag_chip(
            Some(&prefix),
            &label_text,
            suffix.as_deref(),
            &shown_text,
            &shown_text,
            base_class,
            tag,
            Origin::Inspector,
            &self.tag_ctrl,
            &self.attached_keys,
        );
        let root = &attached.root;
        let zone = Zone::Chip(tag.clone(), Origin::Inspector);
        dnd::drop_target(root, &self.ctx.tx, move || zone.clone());
        tag_menu(root, &self.ctx, tag.clone(), Origin::Inspector, editable);
        self.attached.append(root);
        self.attached_chips.borrow_mut().push(ChipEntry {
            tag: tag.clone(),
            compact: attached,
            base_class,
            base_display: text.clone(),
            base_tooltip: text,
        });
    }

    fn library_chip(&self, list: &Listing, tag: &TypedTag) {
        let prefix = format!("{}:", tag.tag_type());
        let label_text = format_tag_label(tag);
        let text = format_tag_display(tag);
        let func = if self.focus_active.get() {
            QueryFunc::Id
        } else {
            self.func_mode.current()
        };
        let shown_text = func.display_chip(&text);
        let known = selectable_tag_chip(
            Some(&prefix),
            &label_text,
            None,
            &shown_text,
            &shown_text,
            "tag-chip",
            tag,
            Origin::Library,
            &self.tag_ctrl,
            &self.attached_keys,
        );
        let root = &known.root;
        let zone = Zone::Chip(tag.clone(), Origin::Library);
        dnd::drop_target(root, &self.ctx.tx, move || zone.clone());
        tag_menu(root, &self.ctx, tag.clone(), Origin::Library, false);
        list.flow.append(root);
        list.chips.borrow_mut().push(ChipEntry {
            tag: tag.clone(),
            compact: known,
            base_class: "tag-chip",
            base_display: text.clone(),
            base_tooltip: text,
        });
    }

    fn type_chip(&self, flow: &WrapBox, entry: &TypeEntry) -> TypeChipEntry {
        let tag_type = &entry.tag_type;
        let base_text = type_chip_text(tag_type);
        let func = if self.focus_active.get() {
            QueryFunc::Id
        } else {
            self.func_mode.current()
        };
        let text = func.display_chip(&base_text);
        let label = tag_chip_label(&text, "tag-chip");
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
        let (captured, sel_press, tx_press, kind_press, ro_press) = (
            mods.clone(),
            self.type_ctrl.selection.clone(),
            self.ctx.tx.clone(),
            tag_type.clone(),
            self.preview_readonly.clone(),
        );
        click.connect_pressed(move |gesture, _, _, _| {
            captured.set(gesture.current_event_state());
            if ro_press.get() {
                return;
            }
            let targets = sel_press.borrow().drag_targets(&kind_press);
            tx_press.emit(Msg::StageTempTypes(targets));
        });
        let (ctrl_rel, kind_rel) = (self.type_ctrl.clone(), tag_type.clone());
        click.connect_released(move |_, _, _, _| {
            ctrl_rel.handle_chip_click(
                kind_rel.clone(),
                ClickMods::from_state(mods.get()),
            );
        });
        label.add_controller(click);
        type_menu(&label, &self.ctx, tag_type.clone());
        let (sel_drag, kind_drag, func_drag, focus_drag) = (
            self.type_ctrl.selection.clone(),
            tag_type.clone(),
            self.func_mode.clone(),
            self.focus_active.clone(),
        );
        dnd::drag_source(&label, move |_| {
            let targets = sel_drag.borrow().drag_targets(&kind_drag);
            let func = if focus_drag.get() {
                QueryFunc::Id
            } else {
                func_drag.current()
            };
            if func != QueryFunc::Id {
                let joined = targets
                    .iter()
                    .map(|t| format!("{t}:"))
                    .collect::<Vec<_>>()
                    .join(" | ");
                let expr = func.apply(&joined);
                let badge = func.display_chip(&joined);
                return Some((
                    badge,
                    dnd::provider(Payload::Operand(expr), &[]),
                ));
            }
            let (badge, payload) = match targets.as_slice() {
                [one] => (
                    format!("{one}:"),
                    Payload::Type(one.clone(), Origin::Library),
                ),
                many => (
                    format!("{} 件の Type", many.len()),
                    Payload::Types(many.to_vec(), Origin::Library),
                ),
            };
            Some((badge, dnd::provider(payload, &[])))
        });
        flow.append(&label);
        TypeChipEntry {
            tag_type: tag_type.clone(),
            match_kind: entry.match_kind,
            widget: label,
        }
    }

    fn load_tags(&self, list: &Listing, system: bool) {
        let filter = self.finder.filter();
        let excluded = self.attached_keys.borrow();
        let mut added = 0usize;
        while added < TAG_PAGE {
            let Some(from) = list.cursor() else {
                return;
            };
            let page = if system {
                self.ctx.db.system_tag_page(&filter, from)
            } else {
                self.ctx.db.user_tag_page(&filter, from)
            };
            for tag in page.entries.iter().filter(|t| !excluded.contains(t)) {
                self.library_chip(list, tag);
                added += 1;
            }
            list.loaded(page.next);
            if page.next.is_none() {
                break;
            }
        }
    }

    fn load_types(&self, list: &Listing, system: bool) {
        let filter = self.finder.filter();
        let excluded = self.attached_type_keys.borrow();
        let mut added = 0usize;
        while added < TAG_PAGE {
            let Some(from) = list.cursor() else {
                return;
            };
            let page = self.ctx.db.type_entry_page(!system, &filter, from);
            let page_len = page.entries.len();
            for entry in page
                .entries
                .iter()
                .filter(|e| !excluded.contains(&e.tag_type))
            {
                let chip = self.type_chip(&list.flow, entry);
                list.type_chips.borrow_mut().push(chip);
                added += 1;
            }
            list.loaded(page.next);
            if page.next.is_none() || page_len < TAG_PAGE {
                break;
            }
        }
    }

    fn key(&self) -> (u64, bool, TagFilter) {
        (self.epoch.get(), self.type_mode.get(), self.finder.filter())
    }

    fn fresh(&self, list: &Listing) -> bool {
        let key = self.key();
        let stale = list.is_stale(&key);
        if stale {
            list.renew(key);
        }
        stale
    }

    fn rebuild_tag_chips(&self) {
        let mut all = self.tag_ctrl.chips.borrow_mut();
        all.clear();
        all.extend(self.attached_chips.borrow().iter().cloned());
        all.extend(self.tags.chips.borrow().iter().cloned());
        all.extend(self.system.chips.borrow().iter().cloned());
    }

    fn rebuild_type_chips(&self) {
        let mut all = self.type_ctrl.chips.borrow_mut();
        all.clear();
        all.extend(self.attached_type_chips.borrow().iter().cloned());
        all.extend(self.tags.type_chips.borrow().iter().cloned());
        all.extend(self.system.type_chips.borrow().iter().cloned());
    }

    fn sync_tag_compaction(&self) {
        sync_wrap_compaction(
            &self.tags_scroll,
            &self.tag_ctrl.chips.borrow(),
            &self.tags_width,
            true,
        );
        let (sc, ch, lw) = (
            self.tags_scroll.clone(),
            self.tag_ctrl.chips.clone(),
            self.tags_width.clone(),
        );
        glib::idle_add_local_once(move || {
            sync_wrap_compaction(&sc, &ch.borrow(), &lw, true);
        });
    }

    fn show_lists(&self) {
        let type_mode = self.type_mode.get();
        let mut rebuilt = false;
        if self.fresh(&self.tags) {
            rebuilt = true;
            if type_mode {
                self.load_types(&self.tags, false);
            } else {
                self.load_tags(&self.tags, false);
            }
        }
        let open = self.system_section.is_expanded();
        if open && self.fresh(&self.system) {
            rebuilt = true;
            if type_mode {
                self.load_types(&self.system, true);
            } else {
                self.load_tags(&self.system, true);
            }
        }
        if type_mode {
            if rebuilt {
                self.rebuild_type_chips();
                self.type_ctrl.retain_visible();
            } else {
                self.type_ctrl.sync_styles();
            }
        } else if rebuilt {
            self.rebuild_tag_chips();
            self.tag_ctrl.retain_visible();
            self.sync_tag_compaction();
        } else {
            self.tag_ctrl.sync_styles();
        }
    }

    pub fn load_more(&self, list: TagList) {
        let system_open = self.system_section.is_expanded();
        let type_mode = self.type_mode.get();
        let mut loaded = false;
        match list {
            TagList::User => {
                if type_mode {
                    self.load_types(&self.tags, false);
                } else {
                    self.load_tags(&self.tags, false);
                }
                loaded = true;
            }
            TagList::System => {
                if type_mode {
                    self.load_types(&self.system, true);
                } else {
                    self.load_tags(&self.system, true);
                }
                loaded = true;
            }
            TagList::Bottom if self.tags.cursor().is_some() => {
                if type_mode {
                    self.load_types(&self.tags, false);
                } else {
                    self.load_tags(&self.tags, false);
                }
                loaded = true;
            }
            TagList::Bottom if system_open => {
                if type_mode {
                    self.load_types(&self.system, true);
                } else {
                    self.load_tags(&self.system, true);
                }
                loaded = true;
            }
            TagList::SystemOpened => self.show_lists(),
            TagList::Bottom => {}
        }
        if loaded {
            if type_mode {
                self.rebuild_type_chips();
                self.type_ctrl.retain_visible();
            } else {
                self.rebuild_tag_chips();
                self.tag_ctrl.sync_styles();
                self.sync_tag_compaction();
            }
        }
    }

    fn sync_attached_layout(&self) {
        self.attached_collapse.sync();
        let collapse = self.attached_collapse.clone();
        glib::idle_add_local_once(move || collapse.sync());
    }

    fn sync_attached(&self, targets: usize, tags: &[(TypedTag, usize)]) {
        self.selected_tag_overlay.set_visible(targets > 0);
        self.selected_tag_box.set_visible(targets > 0);
        if targets == 0 {
            self.attached_collapse.expanded.set(false);
        }
        let filter = self.finder.filter();
        if self.type_mode.get() {
            let (filtered, total) = if targets == 0 {
                (Vec::new(), 0)
            } else {
                let total =
                    attached_types_for_filter(tags, &TagFilter::default())
                        .len();
                (attached_types_for_filter(tags, &filter), total)
            };
            let heading = selected_types_heading(
                targets,
                filtered.len(),
                total,
                !filter.is_empty(),
            );
            self.selected_tag_section.set_label(Some(&heading));
            if !replaced(
                &self.shown_attached,
                ShownAttached::Types(targets, filtered.clone()),
            ) {
                self.type_ctrl.sync_styles();
                self.attached_collapse.sync();
                return;
            }
            self.attached_collapse.expanded.set(false);
            self.attached.remove_all();
            self.attached_chips.borrow_mut().clear();
            self.attached_type_chips.borrow_mut().clear();
            for entry in &filtered {
                let chip = self.type_chip(&self.attached, entry);
                self.attached_type_chips.borrow_mut().push(chip);
            }
            self.attached_keys.borrow_mut().clear();
            let next_keys: Vec<TagType> =
                filtered.iter().map(|e| e.tag_type.clone()).collect();
            if *self.attached_type_keys.borrow() != next_keys {
                *self.attached_type_keys.borrow_mut() = next_keys;
                self.tags.invalidate();
                self.system.invalidate();
            }
            self.rebuild_type_chips();
            self.type_ctrl.retain_visible();
            self.sync_attached_layout();
            return;
        }

        let mut filtered: Vec<(TypedTag, usize)> = if targets == 0 {
            Vec::new()
        } else {
            tags.iter()
                .filter(|(tag, _)| filter.admits(tag))
                .cloned()
                .collect()
        };
        sort_attached_tags_for_filter(&mut filtered, &filter);
        let heading = selected_tags_heading(
            targets,
            filtered.len(),
            tags.len(),
            !filter.is_empty(),
        );
        self.selected_tag_section.set_label(Some(&heading));
        if !replaced(
            &self.shown_attached,
            ShownAttached::Tags(targets, filtered.clone()),
        ) {
            self.tag_ctrl.sync_styles();
            self.attached_collapse.sync();
            return;
        }
        self.attached_collapse.expanded.set(false);
        self.attached.remove_all();
        self.attached_chips.borrow_mut().clear();
        self.attached_type_chips.borrow_mut().clear();
        for (tag, count) in &filtered {
            self.attached_chip(tag, *count, targets);
        }
        self.attached_type_keys.borrow_mut().clear();
        let next_keys: Vec<TypedTag> =
            filtered.iter().map(|(tag, _)| tag.clone()).collect();
        if *self.attached_keys.borrow() != next_keys {
            *self.attached_keys.borrow_mut() = next_keys;
            self.tags.invalidate();
            self.system.invalidate();
        }
        self.rebuild_tag_chips();
        self.tag_ctrl.retain_visible();
        self.sync_tag_compaction();
        self.sync_attached_layout();
    }

    fn refresh_inspector_view(&self) {
        let (targets, tags) = self.last_inspector.borrow().clone();
        let epoch = self.epoch.get();
        self.finder.sync();
        self.sync_filter_frames();
        self.show_create_buttons(&tags, targets, epoch);
        self.sync_attached(targets, &tags);
        self.show_lists();
        self.tag_ctrl.sync_styles();
        self.type_ctrl.sync_styles();
    }

    pub fn show_inspector(
        &self,
        targets: usize,
        tags: Vec<(TypedTag, usize)>,
        epoch: u64,
    ) {
        self.last_inspector.replace((targets, tags));
        self.epoch.set(epoch);
        self.refresh_inspector_view();
    }

    pub fn show_stage(&self, shelf: &StageShelf, trash_mode: bool) {
        set_class(&self.trash, "trash-active", trash_mode);
        self.stage_pane.show(shelf);
    }

    pub fn apply_finder_filter(&self, query: &str) {
        self.finder.set_filter(query);
        self.refresh_inspector_view();
    }

    pub fn add_cut_types(&self, types: Vec<TagType>) -> Option<u64> {
        if types.is_empty() {
            return None;
        }
        let id = self.next_cut_id.get().wrapping_add(1);
        self.next_cut_id.set(id);
        self.cut_types.borrow_mut().push(CutEntry {
            id,
            kind: CutKind::Types(types),
        });
        self.rebuild_cut_type_chips();
        Some(id)
    }

    pub fn add_cut_operand(&self, operand: String) -> Option<u64> {
        if operand.trim().is_empty() {
            return None;
        }
        let id = self.next_cut_id.get().wrapping_add(1);
        self.next_cut_id.set(id);
        self.cut_types.borrow_mut().push(CutEntry {
            id,
            kind: CutKind::Operand(operand),
        });
        self.rebuild_cut_type_chips();
        Some(id)
    }

    pub fn remove_cut_type(&self, id: u64) -> bool {
        let mut list = self.cut_types.borrow_mut();
        let before = list.len();
        list.retain(|entry| entry.id != id);
        let removed = list.len() != before;
        drop(list);
        if removed {
            self.rebuild_cut_type_chips();
        }
        removed
    }

    fn rebuild_cut_type_chips(&self) {
        self.cut_types_flow.remove_all();
        let entries = self.cut_types.borrow().clone();
        self.cut_type_box.set_visible(!entries.is_empty());
        for entry in &entries {
            let chip = self.cut_type_chip(entry);
            self.cut_types_flow.append(&chip);
        }
    }

    fn cut_type_chip(&self, entry: &CutEntry) -> gtk::Widget {
        let id = entry.id;
        match &entry.kind {
            CutKind::Types(types) => self.cut_types_widget(id, types),
            CutKind::Operand(expr) => self.cut_operand_widget(id, expr),
        }
    }

    fn cut_operand_widget(&self, id: u64, expr: &str) -> gtk::Widget {
        let widget: gtk::Widget = tag_chip_label(expr, "tag-chip").upcast();
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
        let cap = mods.clone();
        click.connect_pressed(move |gesture, _, _, _| {
            cap.set(gesture.current_event_state());
        });
        let (focus_rel, ro_rel, tx_rel, expr_rel, cm_rel) = (
            self.focus_active.clone(),
            self.preview_readonly.clone(),
            self.ctx.tx.clone(),
            expr.to_string(),
            self.click_mode.clone(),
        );
        click.connect_released(move |_, _, _, _| {
            if focus_rel.get() || ro_rel.get() {
                return;
            }
            let mode = cm_rel.current(ClickMods::from_state(mods.get()));
            tx_rel.emit(Msg::ApplyFuncQuery {
                mode,
                operands: vec![expr_rel.clone()],
            });
            tx_rel.emit(Msg::RemoveCutType(id));
        });
        widget.add_controller(click);

        let ro_menu = self.preview_readonly.clone();
        context_menu(&widget, &self.ctx, move |panel, tx| {
            if ro_menu.get() {
                return None;
            }
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
            menu.append(&panel.button(
                "枠から消す",
                tx,
                Msg::RemoveCutType(id),
            ));
            Some(menu)
        });
        dnd::chip_source(
            &widget,
            Payload::CutOperand(expr.to_string(), id),
            expr,
        );
        widget
    }

    fn cut_types_widget(&self, id: u64, types: &[TagType]) -> gtk::Widget {
        let text = cut_type_label(types);
        let tooltip = cut_type_tooltip(types);
        let payload = match types {
            [one] => Payload::Type(one.clone(), Origin::CutType(id)),
            many => Payload::Types(many.to_vec(), Origin::CutType(id)),
        };
        let widget: gtk::Widget = if types.len() > 1 {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            row.add_css_class("stack-chip");
            row.append(&stack_icon_widget(18));
            let label = gtk::Label::new(Some(&text));
            label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            label.set_max_width_chars(26);
            row.append(&label);
            row.set_tooltip_text(Some(&tooltip));
            row.upcast()
        } else {
            tag_chip_label(&text, "tag-chip").upcast()
        };

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
        let (cap, tx_p, ts_p, ro_p) = (
            mods.clone(),
            self.ctx.tx.clone(),
            types.to_vec(),
            self.preview_readonly.clone(),
        );
        click.connect_pressed(move |gesture, _, _, _| {
            cap.set(gesture.current_event_state());
            if ro_p.get() {
                return;
            }
            tx_p.emit(Msg::StageTempTypes(ts_p.clone()));
        });
        let (focus_rel, ro_rel, tx_rel, ts_rel, cm_rel, fm_rel) = (
            self.focus_active.clone(),
            self.preview_readonly.clone(),
            self.ctx.tx.clone(),
            types.to_vec(),
            self.click_mode.clone(),
            self.func_mode.clone(),
        );
        click.connect_released(move |_, _, _, _| {
            if focus_rel.get() || ro_rel.get() || ts_rel.is_empty() {
                return;
            }
            let mode = cm_rel.current(ClickMods::from_state(mods.get()));
            let func = fm_rel.current();
            if func != QueryFunc::Id {
                let operands = ts_rel
                    .iter()
                    .map(|t| func.apply(&format!("{t}:")))
                    .collect();
                tx_rel.emit(Msg::ApplyFuncQuery { mode, operands });
                fm_rel.consume_oneshot();
                tx_rel.emit(Msg::RemoveCutType(id));
                return;
            }
            match mode {
                ClickMode::Replace => {
                    tx_rel.emit(Msg::ReplaceQueryTypes(ts_rel.clone()));
                }
                ClickMode::Or => {
                    tx_rel.emit(Msg::AppendQueryOrTypes(ts_rel.clone()));
                }
                ClickMode::And => {
                    tx_rel.emit(Msg::AppendQueryAndTypes(ts_rel.clone()));
                }
                ClickMode::Diff => {
                    tx_rel.emit(Msg::AppendQueryDiffTypes(ts_rel.clone()));
                }
                ClickMode::Nest => {
                    tx_rel.emit(Msg::PrependQueryNestTypes(ts_rel.clone()));
                }
            }
            tx_rel.emit(Msg::RemoveCutType(id));
        });
        widget.add_controller(click);

        let (menu_payload, ro_menu) =
            (payload.clone(), self.preview_readonly.clone());
        context_menu(&widget, &self.ctx, move |panel, tx| {
            if ro_menu.get() {
                return None;
            }
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
            menu.append(&panel.button(
                "下ペインへ仮置き",
                tx,
                Msg::Dropped(menu_payload.clone(), Zone::Stage),
            ));
            menu.append(&panel.button(
                "枠から消す",
                tx,
                Msg::RemoveCutType(id),
            ));
            Some(menu)
        });

        dnd::chip_source(&widget, payload, &text);
        widget
    }

    #[cfg(test)]
    pub(crate) fn show_types_tab(&self) {
        self.type_toggle.set_active(true);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn show_tags_tab(&self) {
        self.type_toggle.set_active(false);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn simulate_tag_click(&self, tag: &TypedTag, ctrl: bool) {
        self.simulate_tag_click_mods(
            tag,
            ClickMods {
                ctrl,
                ..Default::default()
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn simulate_tag_click_mods(
        &self,
        tag: &TypedTag,
        mods: ClickMods,
    ) {
        self.tag_ctrl.handle_chip_click(tag.clone(), mods);
    }

    #[cfg(test)]
    pub(crate) fn simulate_type_click_mods(
        &self,
        tag_type: &TagType,
        mods: ClickMods,
    ) {
        self.type_ctrl.handle_chip_click(tag_type.clone(), mods);
    }

    #[cfg(test)]
    pub(crate) fn set_modifier_keys_for_test(&self, ctrl: bool, alt: bool) {
        self.click_mode.set_modifiers(ctrl, alt);
    }

    #[cfg(test)]
    pub(crate) fn open_click_mode_menu_for_test(&self) {
        open_click_mode_menu(
            &self.click_mode.button,
            &self.click_mode,
            &self.ctx,
        );
    }

    #[cfg(test)]
    pub(crate) fn open_func_mode_menu_for_test(&self) {
        open_func_mode_menu(&self.func_mode.button, &self.func_mode, &self.ctx);
    }

    #[cfg(test)]
    pub(crate) fn visible_tag_order_for_test(&self) -> Vec<TypedTag> {
        self.tag_ctrl.ordered_keys()
    }

    #[cfg(test)]
    pub(crate) fn simulate_rubberband_select(&self, tags: &[TypedTag]) {
        self.simulate_tag_drag(&[], tags);
    }

    #[cfg(test)]
    pub(crate) fn simulate_rubberband_add(&self, tags: &[TypedTag]) {
        let base = self.tag_ctrl.selection.borrow().items().to_vec();
        self.simulate_tag_drag(&base, tags);
    }

    #[cfg(test)]
    fn simulate_tag_drag(&self, base: &[TypedTag], tags: &[TypedTag]) {
        if self.tab() != SideTab::Tags {
            return;
        }
        self.tag_ctrl
            .selection
            .borrow_mut()
            .set_from_drag(base, tags);
        self.tag_ctrl.sync_styles();
        self.tag_ctrl.commit_selection();
    }

    #[cfg(test)]
    pub(crate) fn simulate_type_rubberband_select(&self, types: &[TagType]) {
        self.type_ctrl
            .selection
            .borrow_mut()
            .set_from_drag(&[], types);
        self.type_ctrl.sync_styles();
        self.type_ctrl.commit_selection();
    }

    #[cfg(test)]
    pub(crate) fn backspace_finder_kind_ghost_for_test(&self) -> bool {
        self.finder.input.clear_ghost_if_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;
    use ttfm::types::ItemId;
    use ttfm::TypedTag;

    use super::{
        attached_max_chips_height, attached_toggle_label,
        attached_types_for_filter, can_attach_wanted, chip_range,
        click_mode_visual, cut_type_label, dragged_stage_height,
        effective_click_mode, is_interactive_target, modifier_state_after_key,
        next_click_mode, resolve_drag_origin, selected_tags_heading,
        selected_types_heading, should_clear_stage_hover_mute,
        sort_attached_tags_for_filter, stage_expanded_height, type_chip_text,
        widget_rect, ClickMode, ClickMods, Side, SideTab,
    };
    use crate::app::{Msg, StageShelf, Staged};
    use crate::model::db::{Db, TagFilter, TypeEntry, TypeMatch};
    use crate::model::query::{
        analyze_query_chips, ChipQueryRole, QueryFunc, STAR_QUERY,
    };
    use crate::model::tags::parse_tag;
    use crate::model::ui_prefs::ClickModePrefs;
    use crate::ui::dnd::Origin;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;
    use ttfm::TagType;

    fn test_ctx_with_rx() -> (Ctx, relm4::Receiver<Msg>) {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        (ctx, rx)
    }

    fn test_ctx() -> Ctx {
        test_ctx_with_rx().0
    }

    fn run_show_inspector_keeps_tab_and_toggles_frames() {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        assert_eq!(side.tab(), SideTab::Tags);
        assert!(!side.selected_tag_box.is_visible());

        let tags = vec![(parse_tag("project:selector").unwrap(), 1)];
        side.show_inspector(1, tags.clone(), 1);
        assert_eq!(side.tab(), SideTab::Tags);
        assert!(side.selected_tag_box.is_visible());

        side.show_types_tab();
        side.show_inspector(1, tags, 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert!(side.selected_tag_box.is_visible());

        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert!(!side.selected_tag_box.is_visible());
    }

    #[test]
    fn show_inspector_keeps_active_tab_and_toggles_selected_frames() {
        crate::on_gtk_thread(run_show_inspector_keeps_tab_and_toggles_frames);
    }

    async fn collect_msgs(
        rx: relm4::Receiver<Msg>,
        seen: Rc<RefCell<Vec<Msg>>>,
    ) {
        while let Some(msg) = rx.recv().await {
            seen.borrow_mut().push(msg);
        }
    }

    fn drain_msgs(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    fn run_set_focused_switches_click_mode() {
        let (ctx, rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));
        let side = Side::new(&ctx);
        side.show_inspector(0, Vec::new(), 1);
        let tag_a = parse_tag("project:selector").unwrap();
        let tag_b = parse_tag("status:todo").unwrap();
        drain_msgs(&seen);

        side.set_focused(true);
        side.simulate_tag_click(&tag_a, false);
        assert!(side.has_tag_selection());
        assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_a.clone()]);
        side.simulate_tag_click(&tag_b, false);
        assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_b.clone()]);
        let msgs = drain_msgs(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::TagSelectionChanged(_))));
        assert!(!msgs.iter().any(|m| matches!(m, Msg::ReplaceQueryTags(_))));

        side.set_focused(false);
        side.simulate_tag_click(&tag_a, false);
        assert!(side.has_tag_selection());
        let msgs = drain_msgs(&seen);
        let wanted = vec![tag_a.clone()];
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::ReplaceQueryTags(t) if t == &wanted)));

        side.simulate_tag_click(&tag_a, false);
        assert!(!side.has_tag_selection());
        let msgs = drain_msgs(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::ReplaceQueryTags(t) if t.is_empty())));
    }

    #[test]
    fn set_focused_switches_tag_click_between_single_select_and_query() {
        crate::on_gtk_thread(run_set_focused_switches_click_mode);
    }

    fn run_sync_query_chips_and_restore() {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        side.show_inspector(0, Vec::new(), 1);
        let tag_a = parse_tag("project:selector").unwrap();
        let tag_b = parse_tag("status:todo").unwrap();

        side.sync_query_chips(&analyze_query_chips(
            "project:selector - status:todo",
        ));
        assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_a.clone()]);
        let chip_class = |target: &ttfm::TypedTag, class: &str| {
            side.tag_ctrl
                .chips
                .borrow()
                .iter()
                .find(|entry| entry.tag == *target)
                .expect("tag chip must exist")
                .compact
                .root
                .has_css_class(class)
        };
        assert!(chip_class(&tag_a, "tag-chip-selected"));
        assert!(chip_class(&tag_b, "tag-chip-query-not"));

        side.sync_query_chips(&analyze_query_chips(
            "project:selector & status:todo",
        ));
        assert!(!side.has_tag_selection());
        assert!(chip_class(&tag_a, "tag-chip-query-and"));
        assert!(chip_class(&tag_b, "tag-chip-query-and"));

        side.sync_query_chips(&analyze_query_chips(
            "project:selector - status:todo",
        ));
        side.set_focused(true);
        assert!(!side.has_tag_selection());
        assert!(!chip_class(&tag_a, "tag-chip-selected"));
        assert!(!chip_class(&tag_b, "tag-chip-query-not"));
        side.simulate_tag_click(&tag_b, false);
        assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_b.clone()]);

        side.set_focused(false);
        assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_a.clone()]);
        assert!(chip_class(&tag_a, "tag-chip-selected"));
        assert!(chip_class(&tag_b, "tag-chip-query-not"));

        side.sync_query_chips(&analyze_query_chips(STAR_QUERY));
        assert!(!side.has_tag_selection());
    }

    #[test]
    fn sync_query_chips_applies_or_and_not_classes_and_restores_after_focus() {
        crate::on_gtk_thread(run_sync_query_chips_and_restore);
    }

    fn run_stage_and_tag_selection_unit() {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let mut shelf = StageShelf::default();
        shelf.push_explicit(Staged::Items(vec![
            (ItemId::Stored(1), "one.rs".into()),
            (ItemId::Stored(2), "two.rs".into()),
        ]));
        shelf.sync_selected_tags(vec![parse_tag("status:todo").unwrap()]);
        side.show_stage(&shelf, false);

        let first = side
            .stage_pane
            .chips
            .first_child()
            .and_downcast::<gtk::Button>()
            .unwrap();
        let second =
            first.next_sibling().and_downcast::<gtk::Button>().unwrap();
        assert!(first.has_css_class("stack-chip"));
        assert!(first.has_css_class("stage-pinned"));
        assert!(!first.has_css_class("stage-temp"));
        assert!(second.has_css_class("stage-temp"));
        assert!(!second.has_css_class("stage-pinned"));
        assert!(second.has_css_class("stage-temp-rank-10"));
        assert!(!side.has_tag_selection());

        side.show_inspector(0, Vec::new(), 1);
        let tag = parse_tag("project:selector").unwrap();
        side.simulate_rubberband_select(&[tag]);
        assert!(side.has_tag_selection());
        side.tag_ctrl.clear_selection();
        assert!(!side.has_tag_selection());

        assert!(!side.is_stage_expanded());
        side.stage_pane.toggle_expanded();
        assert!(side.is_stage_expanded());
        side.stage_pane.search_entry.set_text("status");
        side.stage_pane.toggle_expanded();
        assert!(!side.is_stage_expanded());
    }

    #[test]
    fn show_stage_and_clear_tag_selection_unit() {
        crate::on_gtk_thread(run_stage_and_tag_selection_unit);
    }

    #[test]
    fn stage_expanded_height_and_drag_clamp_bounds() {
        assert_eq!(stage_expanded_height(700, None), 296);
        assert_eq!(stage_expanded_height(0, None), 160);
        assert_eq!(stage_expanded_height(700, Some(20)), 100);
        assert_eq!(stage_expanded_height(700, Some(900)), 486);

        assert_eq!(dragged_stage_height(200, -40.0, 700), 240);
        assert_eq!(dragged_stage_height(200, 40.0, 700), 160);
        assert_eq!(dragged_stage_height(200, 500.0, 700), 100);
        assert_eq!(dragged_stage_height(200, -500.0, 700), 486);
    }

    #[test]
    fn stage_hover_unmute_distance_threshold() {
        assert!(!should_clear_stage_hover_mute(None, (10.0, 20.0)));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (10.0, 20.0)
        ));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (13.0, 20.0)
        ));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (12.0, 22.0)
        ));
        assert!(should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (13.1, 20.0)
        ));
        assert!(should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (12.5, 22.5)
        ));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (f64::NAN, 20.0)
        ));
    }

    #[test]
    fn attached_types_for_filter_deduplicates_and_orders_by_match_tier() {
        let tags = vec![
            (parse_tag("status:todo").unwrap(), 1),
            (parse_tag("project:a").unwrap(), 1),
            (parse_tag("filename:a").unwrap(), 1),
            (parse_tag("name:todo").unwrap(), 1),
            (parse_tag("todo_list:alpha").unwrap(), 1),
            (parse_tag("project:b").unwrap(), 1),
            (parse_tag("null:ignored").unwrap(), 1),
        ];
        assert_eq!(
            attached_types_for_filter(&tags, &TagFilter::default()),
            vec![
                TypeEntry {
                    tag_type: TagType::from("status"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("project"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("filename"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("name"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("todo_list"),
                    match_kind: TypeMatch::Direct,
                },
            ]
        );
        assert_eq!(
            attached_types_for_filter(&tags, &TagFilter::parse("todo")),
            vec![
                TypeEntry {
                    tag_type: TagType::from("todo_list"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("status"),
                    match_kind: TypeMatch::Indirect,
                },
                TypeEntry {
                    tag_type: TagType::from("name"),
                    match_kind: TypeMatch::Indirect,
                },
            ]
        );
        assert_eq!(
            attached_types_for_filter(&tags, &TagFilter::parse("name")),
            vec![
                TypeEntry {
                    tag_type: TagType::from("name"),
                    match_kind: TypeMatch::Exact,
                },
                TypeEntry {
                    tag_type: TagType::from("filename"),
                    match_kind: TypeMatch::Direct,
                },
            ]
        );
        assert!(
            attached_types_for_filter(&[], &TagFilter::default()).is_empty()
        );
    }

    #[test]
    fn type_chip_text_uses_trailing_colon() {
        assert_eq!(type_chip_text(&TagType::from("album")), "album:");
        assert_eq!(type_chip_text(&TagType::from("size")), "size:");
        assert_eq!(type_chip_text(&TagType::from("item_id")), "item_id:");
    }

    #[test]
    fn sort_attached_tags_for_filter_places_exact_first_and_keeps_order() {
        let extra = parse_tag("status:todo_extra").unwrap();
        let proj = parse_tag("project:alpha").unwrap();
        let exact = parse_tag("status:todo").unwrap();
        let mut items =
            vec![(extra.clone(), 1), (proj.clone(), 2), (exact.clone(), 1)];
        sort_attached_tags_for_filter(
            &mut items,
            &TagFilter::new("status", "todo"),
        );
        assert_eq!(items, vec![(exact, 1), (extra, 1), (proj, 2)]);
    }

    #[test]
    fn can_attach_wanted_checks_targets_definability_and_full_coverage() {
        let todo = parse_tag("status:todo").unwrap();
        let attached = vec![(todo.clone(), 1)];
        assert!(!can_attach_wanted("status:todo", &attached, 0));
        assert!(!can_attach_wanted("status:todo", &attached, 1));
        assert!(can_attach_wanted("status:todo", &attached, 2));
        assert!(can_attach_wanted("project:brandnew", &attached, 1));
        assert!(!can_attach_wanted("size:10", &attached, 1));
        assert!(!can_attach_wanted("invalid", &attached, 1));
    }

    #[test]
    fn resolve_drag_origin_uses_inspector_only_when_all_selected_attached() {
        let a = parse_tag("status:todo").unwrap();
        let b = parse_tag("project:selector").unwrap();
        let attached = vec![a.clone()];
        assert_eq!(
            resolve_drag_origin(
                std::slice::from_ref(&a),
                &attached,
                Origin::Library
            ),
            Origin::Library
        );
        assert_eq!(
            resolve_drag_origin(
                std::slice::from_ref(&a),
                &attached,
                Origin::Inspector
            ),
            Origin::Inspector
        );
        assert_eq!(
            resolve_drag_origin(
                &[a.clone(), b.clone()],
                &attached,
                Origin::Inspector
            ),
            Origin::Library
        );
        let both = vec![a.clone(), b.clone()];
        assert_eq!(
            resolve_drag_origin(&[a, b], &both, Origin::Library),
            Origin::Inspector
        );
    }

    #[test]
    fn is_interactive_target_allows_expander_body_gaps() {
        crate::on_gtk_thread(|| {
            let stop = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let expander = gtk::Expander::new(Some("システム"));
            let sys_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let flow = gtk::FlowBox::new();
            let chip = gtk::Label::new(Some("size:10"));
            chip.add_css_class("tag-chip");
            let more = gtk::Button::with_label("もっと見る");
            flow.insert(&chip, -1);
            sys_box.append(&flow);
            sys_box.append(&more);
            expander.set_child(Some(&sys_box));
            expander.set_expanded(true);
            stop.append(&expander);

            assert!(is_interactive_target(
                Some(expander.clone().upcast()),
                &stop
            ));
            let title = expander.label_widget().unwrap();
            assert!(is_interactive_target(Some(title), &stop));
            assert!(!is_interactive_target(Some(sys_box.upcast()), &stop));
            assert!(!is_interactive_target(Some(flow.upcast()), &stop));
            assert!(is_interactive_target(Some(chip.upcast()), &stop));
            assert!(is_interactive_target(Some(more.upcast()), &stop));
        });
    }

    #[test]
    fn widget_rect_returns_none_for_unmapped_widget() {
        crate::on_gtk_thread(|| {
            let overlay = gtk::Overlay::new();
            let label = gtk::Label::new(Some("hidden"));
            assert!(widget_rect(&label.upcast(), &overlay).is_none());
        });
    }

    #[test]
    fn selected_section_headings_include_target_and_item_counts() {
        assert_eq!(
            selected_tags_heading(1, 5, 5, false),
            "対象: 1 件・5 タグ (灰色は編集不可)"
        );
        assert_eq!(
            selected_tags_heading(3, 0, 0, false),
            "対象: 3 件・0 タグ (灰色は編集不可)"
        );
        assert_eq!(
            selected_tags_heading(1, 2, 7, true),
            "対象: 1 件・2/7 タグ (絞込中)"
        );
        assert_eq!(
            selected_types_heading(2, 4, 4, false),
            "対象: 2 件・4 Type"
        );
        assert_eq!(
            selected_types_heading(2, 1, 5, true),
            "対象: 2 件・1/5 Type (絞込中)"
        );
    }

    #[test]
    fn filter_heading_text_formats_tag_and_type_filters() {
        use super::filter_heading_text;

        assert_eq!(filter_heading_text("", &TagFilter::default()), None);
        assert_eq!(
            filter_heading_text("todo", &TagFilter::parse("todo")),
            Some("絞り込み中: todo".to_string())
        );
        assert_eq!(
            filter_heading_text(
                "status:todo",
                &TagFilter::parse("status:todo")
            ),
            Some("絞り込み中: status:todo".to_string())
        );
        assert_eq!(
            filter_heading_text(":todo", &TagFilter::parse(":todo")),
            Some("絞り込み中: :todo".to_string())
        );
    }

    #[test]
    fn side_expanders_default_expanded_and_reset_on_focus_exit() {
        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx);
            assert!(side.selected_tag_section.is_expanded());
            assert!(side.system_section.is_expanded());
            assert_eq!(
                side.selected_tag_section.widget_name(),
                "selected-tags-expander"
            );
            assert_eq!(
                side.system_section.widget_name(),
                "system-tags-expander"
            );

            side.set_focused(true);
            side.selected_tag_section.set_expanded(false);
            assert!(!side.selected_tag_section.is_expanded());

            side.set_focused(false);
            assert!(side.selected_tag_section.is_expanded());
        });
    }

    #[test]
    fn cut_type_entry_formats_single_and_stack_labels() {
        assert_eq!(cut_type_label(&[]), "");
        assert_eq!(cut_type_label(&[TagType::from("status")]), "status:");
        assert_eq!(
            cut_type_label(&[
                TagType::from("status"),
                TagType::from("project"),
            ]),
            "status: (+1)"
        );
    }

    #[test]
    fn side_cut_types_add_deduplicates_keeps_finder_and_removes_on_consume() {
        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx);
            assert!(!side.cut_type_box.is_visible());
            side.finder.input.set_value("existing", false);

            let id1 =
                side.add_cut_types(vec![TagType::from("status")]).unwrap();
            assert_eq!(side.tab(), SideTab::Tags);
            assert!(side.cut_type_box.is_visible());
            assert_eq!(side.finder.input.entry.text(), "existing");
            assert_eq!(side.cut_types.borrow().len(), 1);

            let id2 = side
                .add_cut_types(vec![
                    TagType::from("status"),
                    TagType::from("project"),
                ])
                .unwrap();
            assert_eq!(side.cut_types.borrow().len(), 2);

            assert!(side.remove_cut_type(id1));
            assert!(side.cut_type_box.is_visible());
            assert_eq!(side.cut_types.borrow().len(), 1);

            assert!(side.remove_cut_type(id2));
            assert!(!side.cut_type_box.is_visible());
            assert!(!side.remove_cut_type(id2));
        });
    }

    #[test]
    fn ghost_entry_stashes_restores_replaces_and_clears_on_backspace() {
        crate::on_gtk_thread(|| {
            use super::GhostEntry;

            let (ctx, _rx) = test_ctx_with_rx();
            let pending = Rc::new(RefCell::new(None));
            let entry = GhostEntry::new(&ctx.tx, &pending, "Type");

            entry.set_value("status", true);
            assert_eq!(entry.effective_text(), "status");
            assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));

            entry.on_focus_in();
            assert_eq!(entry.entry.text(), "");
            assert_eq!(
                entry.entry.placeholder_text().as_deref(),
                Some("status")
            );
            assert_eq!(entry.effective_text(), "status");

            entry.on_focus_out();
            assert_eq!(entry.entry.text(), "status");
            assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));

            entry.on_focus_in();
            entry.entry.set_text("proj");
            assert_eq!(entry.effective_text(), "proj");
            assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));
            entry.on_focus_out();
            assert_eq!(entry.entry.text(), "proj");

            entry.on_focus_in();
            assert!(entry.clear_ghost_if_empty());
            assert_eq!(entry.effective_text(), "");
            assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));
            assert!(!entry.clear_ghost_if_empty());
        });
    }

    #[test]
    fn finder_pin_visual_switches_icon_and_tooltip() {
        use super::finder_pin_visual;

        assert_eq!(
            finder_pin_visual(false),
            ("view-pin-symbolic", "絞り込みを固定")
        );
        assert_eq!(
            finder_pin_visual(true),
            ("edit-clear-symbolic", "固定を解除してクリア")
        );
    }

    #[test]
    fn finder_pin_off_clears_and_unpinned_auto_clears() {
        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx);

            assert_eq!(
                side.finder.pin.icon_name().as_deref(),
                Some("view-pin-symbolic")
            );
            side.apply_finder_filter("status:todo");
            assert!(side.has_finder_filter());
            assert!(!side.is_finder_pinned());
            assert!(side.clear_finder_if_unpinned());
            assert!(!side.has_finder_filter());
            assert!(!side.clear_finder_if_unpinned());

            side.apply_finder_filter("status:todo");
            side.set_finder_pinned(true);
            assert!(side.is_finder_pinned());
            assert_eq!(
                side.finder.pin.icon_name().as_deref(),
                Some("edit-clear-symbolic")
            );
            assert!(!side.clear_finder_if_unpinned());
            assert!(side.has_finder_filter());

            side.set_finder_pinned(false);
            assert!(!side.is_finder_pinned());
            assert_eq!(
                side.finder.pin.icon_name().as_deref(),
                Some("view-pin-symbolic")
            );
            assert!(!side.has_finder_filter());
        });
    }

    #[test]
    fn ghost_entry_reacts_to_event_controller_focus() {
        crate::on_gtk_thread(|| {
            use super::GhostEntry;

            let (ctx, _rx) = test_ctx_with_rx();
            let pending = Rc::new(RefCell::new(None));
            let ge = GhostEntry::new(&ctx.tx, &pending, "Type");
            ge.set_value("status", true);

            let ctrls = ge.entry.observe_controllers();
            let focus = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|c| c.downcast::<gtk::EventControllerFocus>().ok())
                .expect("GhostEntry must use EventControllerFocus");

            focus.emit_by_name::<()>("enter", &[]);
            assert_eq!(ge.entry.text(), "");
            assert_eq!(ge.entry.placeholder_text().as_deref(), Some("status"));
            assert_eq!(ge.effective_text(), "status");

            focus.emit_by_name::<()>("leave", &[]);
            assert_eq!(ge.entry.text(), "status");
            assert_eq!(ge.entry.placeholder_text().as_deref(), Some("*"));
        });
    }

    #[test]
    fn ghost_entry_set_value_for_edit_keeps_text_until_reentry() {
        crate::on_gtk_thread(|| {
            use super::GhostEntry;

            let (ctx, _rx) = test_ctx_with_rx();
            let pending = Rc::new(RefCell::new(None));
            let ge = GhostEntry::new(&ctx.tx, &pending, "Type");
            ge.set_value_for_edit("status:");
            assert_eq!(ge.entry.text(), "status:");
            assert_eq!(ge.entry.placeholder_text().as_deref(), Some("*"));

            let ctrls = ge.entry.observe_controllers();
            let focus = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|c| c.downcast::<gtk::EventControllerFocus>().ok())
                .expect("GhostEntry must use EventControllerFocus");

            focus.emit_by_name::<()>("enter", &[]);
            assert_eq!(ge.entry.text(), "status:");
            assert_eq!(ge.entry.placeholder_text().as_deref(), Some("*"));

            focus.emit_by_name::<()>("leave", &[]);
            focus.emit_by_name::<()>("enter", &[]);
            assert_eq!(ge.entry.text(), "");
            assert_eq!(ge.entry.placeholder_text().as_deref(), Some("status:"));
        });
    }

    #[test]
    fn should_clear_finder_focus_excludes_only_finder_entries() {
        crate::on_gtk_thread(|| {
            use super::should_clear_finder_focus;

            let ctx = test_ctx();
            let side = Side::new(&ctx);
            let input = &side.finder.input.entry;
            let text_child = input
                .first_child()
                .expect("gtk::Entry has internal Text child");

            assert!(!should_clear_finder_focus(
                Some(input.upcast_ref()),
                input
            ));
            assert!(!should_clear_finder_focus(Some(&text_child), input));
            assert!(should_clear_finder_focus(
                Some(side.finder.root.upcast_ref()),
                input
            ));
            assert!(should_clear_finder_focus(
                Some(side.inspector.upcast_ref()),
                input
            ));
            assert!(should_clear_finder_focus(None, input));
        });
    }

    #[test]
    fn type_toggle_switches_tags_and_types_with_scissors_drag_swap() {
        crate::on_gtk_thread(|| {
            use crate::ui::dnd::{set_active_drag, Payload};

            let ctx = test_ctx();
            let side = Side::new(&ctx);
            let stack = side
                .type_toggle
                .child()
                .and_downcast::<gtk::Stack>()
                .expect("type toggle must contain Stack");
            assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
            assert!(!side.type_toggle.has_css_class("side-type-scissors"));
            let off_img = stack
                .child_by_name("icon-off")
                .and_downcast::<gtk::Image>()
                .expect("icon-off must be Image");
            let on_img = stack
                .child_by_name("icon-on")
                .and_downcast::<gtk::Image>()
                .expect("icon-on must be Image");
            assert_eq!(off_img.pixel_size(), 22);
            assert_eq!(on_img.pixel_size(), 22);

            set_active_drag(Some(Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Library,
            )));
            assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
            assert!(side.type_toggle.has_css_class("side-type-scissors"));

            set_active_drag(None);
            assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
            assert!(!side.type_toggle.has_css_class("side-type-scissors"));
            let off_img = stack
                .child_by_name("icon-off")
                .and_downcast::<gtk::Image>()
                .expect("icon-off must be Image");
            let on_img = stack
                .child_by_name("icon-on")
                .and_downcast::<gtk::Image>()
                .expect("icon-on must be Image");
            assert_eq!(off_img.pixel_size(), 22);
            assert_eq!(on_img.pixel_size(), 22);

            side.apply_finder_filter("todo");
            side.show_types_tab();
            assert_eq!(stack.visible_child_name().as_deref(), Some("icon-on"));
            side.show_inspector(0, Vec::new(), 1);
            assert_eq!(side.tab(), SideTab::Types);
            assert!(side.type_toggle.has_css_class("side-type-active"));
            let status_entry = side
                .type_ctrl
                .chips
                .borrow()
                .iter()
                .find(|c| c.tag_type == TagType::from("status"))
                .cloned()
                .expect("status: must appear via status:todo label match");
            assert_eq!(status_entry.match_kind, TypeMatch::Indirect);
            assert!(status_entry.widget.has_css_class("tag-chip-indirect"));
        });
    }

    #[test]
    fn side_header_places_type_toggle_left_and_trash_right() {
        fn has_trash_btn(root: &gtk::Widget) -> bool {
            let mut stack = vec![root.clone()];
            while let Some(w) = stack.pop() {
                if let Some(b) = w.downcast_ref::<gtk::Button>() {
                    if b.widget_name() == "side-trash-button"
                        || b.icon_name().as_deref()
                            == Some("user-trash-symbolic")
                    {
                        return true;
                    }
                }
                let mut child = w.first_child();
                while let Some(c) = child {
                    stack.push(c.clone());
                    child = c.next_sibling();
                }
            }
            false
        }

        crate::on_gtk_thread(|| {
            let (ctx, rx) = test_ctx_with_rx();
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));
            let side = Side::new(&ctx);
            let row = side
                .type_toggle
                .parent()
                .and_downcast::<gtk::Box>()
                .expect("type_toggle must sit in header_row");
            assert_eq!(
                row.first_child(),
                Some(side.type_toggle.clone().upcast::<gtk::Widget>())
            );
            assert_eq!(
                row.last_child(),
                Some(side.trash.clone().upcast::<gtk::Widget>())
            );
            assert_eq!(side.trash.widget_name(), "side-trash-button");
            let overlay = side
                .trash
                .child()
                .and_downcast::<gtk::Overlay>()
                .expect("trash child must be gtk::Overlay");
            let base = overlay
                .child()
                .and_downcast::<gtk::Image>()
                .expect("trash base child must be gtk::Image");
            assert_eq!(base.widget_name(), "trash-base-icon");
            assert_eq!(
                base.icon_name().as_deref(),
                Some("user-trash-symbolic")
            );
            let forbid = base
                .next_sibling()
                .and_downcast::<gtk::Image>()
                .expect("trash overlay must include forbidden gtk::Image");
            assert_eq!(forbid.widget_name(), "trash-forbidden-icon");
            assert_eq!(
                forbid.icon_name().as_deref(),
                Some("action-unavailable-symbolic")
            );
            assert!(!forbid.is_visible());
            assert!(!has_trash_btn(side.stage.upcast_ref()));

            side.show_stage(&StageShelf::default(), true);
            assert!(side.trash.has_css_class("trash-active"));
            side.show_stage(&StageShelf::default(), false);
            assert!(!side.trash.has_css_class("trash-active"));

            side.trash.emit_clicked();
            let msgs = drain_msgs(&seen);
            assert!(matches!(msgs.as_slice(), [Msg::ToggleTrash]), "{msgs:?}");
        });
    }

    #[test]
    fn trash_button_updates_classes_and_forbidden_icon_on_drag() {
        use crate::ui::dnd::{set_active_drag, set_focus_active, Payload};
        use ttfm::types::ItemId;

        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx);
            let overlay =
                side.trash.child().and_downcast::<gtk::Overlay>().unwrap();
            let forbid = overlay
                .child()
                .unwrap()
                .next_sibling()
                .and_downcast::<gtk::Image>()
                .unwrap();

            assert!(!side.trash.has_css_class("trash-drop-ready"));
            assert!(!side.trash.has_css_class("trash-drop-forbidden"));
            assert!(!forbid.is_visible());

            // Deletable: Items & Library custom Tag/Type.
            let lib_tag = Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Library,
            );
            let lib_type =
                Payload::Type(TagType::from("status"), Origin::Library);
            for payload in
                [Payload::Items(vec![ItemId::Stored(1)]), lib_tag, lib_type]
            {
                set_active_drag(Some(payload.clone()));
                assert!(
                    side.trash.has_css_class("trash-drop-ready"),
                    "{payload:?}"
                );
                assert!(
                    !side.trash.has_css_class("trash-drop-forbidden"),
                    "{payload:?}"
                );
                assert!(!forbid.is_visible(), "{payload:?}");
            }

            // Focus-dependent Inspector tag: forbidden when unfocused.
            let ins_tag = Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Inspector,
            );
            set_focus_active(false);
            set_active_drag(Some(ins_tag.clone()));
            assert!(side.trash.has_css_class("trash-drop-forbidden"));
            assert!(!side.trash.has_css_class("trash-drop-ready"));
            assert!(forbid.is_visible());

            set_focus_active(true);
            set_active_drag(Some(ins_tag));
            assert!(side.trash.has_css_class("trash-drop-ready"));
            assert!(!side.trash.has_css_class("trash-drop-forbidden"));
            assert!(!forbid.is_visible());

            // Non-deletable system tag/type & query.
            for payload in [
                Payload::Tag(parse_tag("size:10").unwrap(), Origin::Library),
                Payload::Type(TagType::from("name"), Origin::Library),
                Payload::Query("status:todo".into()),
            ] {
                set_active_drag(Some(payload.clone()));
                assert!(
                    side.trash.has_css_class("trash-drop-forbidden"),
                    "{payload:?}"
                );
                assert!(
                    !side.trash.has_css_class("trash-drop-ready"),
                    "{payload:?}"
                );
                assert!(forbid.is_visible(), "{payload:?}");
            }

            set_active_drag(None);
            set_focus_active(false);
            assert!(!side.trash.has_css_class("trash-drop-ready"));
            assert!(!side.trash.has_css_class("trash-drop-forbidden"));
            assert!(!forbid.is_visible());
        });
    }

    #[test]
    fn side_preview_readonly_blocks_edits_selection_and_keeps_search() {
        use crate::ui::dnd::is_drag_blocked;

        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx);
            side.apply_finder_filter("newkind:demo");
            side.show_inspector(0, Vec::new(), 1);
            assert!(side.create_tag.button.is_visible());

            let todo = parse_tag("status:todo").unwrap();
            side.tag_ctrl
                .handle_chip_click(todo.clone(), ClickMods::default());
            assert!(side.has_tag_selection());

            side.set_preview_readonly(true);
            assert!(side.inspector.has_css_class("side-preview-readonly"));
            assert!(is_drag_blocked());
            assert!(!side.has_tag_selection());
            assert!(!side.create_tag.button.is_visible());
            assert!(!side.create_type.button.is_visible());
            assert!(!side.create_attach.button.is_visible());

            side.tag_ctrl.handle_chip_click(todo, ClickMods::default());
            assert!(!side.has_tag_selection());

            side.show_types_tab();
            assert_eq!(side.tab(), SideTab::Types);
            side.type_ctrl.handle_chip_click(
                TagType::from("status"),
                ClickMods::default(),
            );
            assert!(!side.has_type_selection());
            assert!(!side.create_type.button.is_visible());

            side.show_tags_tab();
            side.apply_finder_filter("status:todo");
            assert!(side.has_finder_filter());

            side.apply_finder_filter("newkind:demo");
            side.set_preview_readonly(false);
            assert!(!side.inspector.has_css_class("side-preview-readonly"));
            assert!(!is_drag_blocked());
            assert!(side.create_tag.button.is_visible());
        });
    }

    #[test]
    fn click_mode_helpers_and_range_behave_as_designed() {
        use relm4::gtk::gdk;

        let default_prefs = ClickModePrefs::default();
        assert_eq!(
            next_click_mode(ClickMode::Replace, false, &default_prefs.cycle),
            ClickMode::Or
        );
        assert_eq!(
            next_click_mode(ClickMode::Or, false, &default_prefs.cycle),
            ClickMode::And
        );
        assert_eq!(
            next_click_mode(ClickMode::And, false, &default_prefs.cycle),
            ClickMode::Replace
        );
        let custom_cycle =
            vec![ClickMode::Replace, ClickMode::Diff, ClickMode::Nest];
        assert_eq!(
            next_click_mode(ClickMode::Replace, false, &custom_cycle),
            ClickMode::Diff
        );
        assert_eq!(
            next_click_mode(ClickMode::Diff, false, &custom_cycle),
            ClickMode::Nest
        );
        assert_eq!(
            next_click_mode(ClickMode::Nest, false, &custom_cycle),
            ClickMode::Replace
        );
        assert_eq!(
            next_click_mode(ClickMode::And, false, &custom_cycle),
            ClickMode::Replace
        );
        assert_eq!(
            next_click_mode(ClickMode::Replace, true, &custom_cycle),
            ClickMode::Or
        );
        assert_eq!(
            next_click_mode(ClickMode::Or, true, &custom_cycle),
            ClickMode::Replace
        );
        assert_eq!(
            next_click_mode(ClickMode::Nest, true, &custom_cycle),
            ClickMode::Replace
        );

        let custom_prefs = ClickModePrefs {
            cycle: custom_cycle,
            ctrl: ClickMode::Diff,
            alt: ClickMode::Nest,
        };
        assert_eq!(
            effective_click_mode(
                ClickMode::Replace,
                false,
                true,
                false,
                &custom_prefs
            ),
            ClickMode::Diff
        );
        assert_eq!(
            effective_click_mode(
                ClickMode::Replace,
                false,
                false,
                true,
                &custom_prefs
            ),
            ClickMode::Nest
        );
        assert_eq!(
            effective_click_mode(
                ClickMode::Replace,
                true,
                false,
                true,
                &custom_prefs
            ),
            ClickMode::Replace
        );
        assert_eq!(
            effective_click_mode(
                ClickMode::Nest,
                true,
                false,
                false,
                &custom_prefs
            ),
            ClickMode::Replace
        );
        assert_eq!(
            effective_click_mode(
                ClickMode::Replace,
                true,
                true,
                false,
                &custom_prefs
            ),
            ClickMode::Or
        );

        assert_eq!(click_mode_visual(ClickMode::Replace, false).0, "🡔");
        assert_eq!(click_mode_visual(ClickMode::Replace, false).1, None);
        assert_eq!(click_mode_visual(ClickMode::Replace, true).0, ".");
        assert_eq!(
            click_mode_visual(ClickMode::Or, false).1,
            Some("click-mode-or")
        );
        assert_eq!(
            click_mode_visual(ClickMode::And, false).1,
            Some("click-mode-and")
        );
        assert_eq!(click_mode_visual(ClickMode::Diff, false).0, "-");
        assert_eq!(
            click_mode_visual(ClickMode::Diff, false).1,
            Some("click-mode-diff")
        );
        assert_eq!(click_mode_visual(ClickMode::Nest, false).0, "&:");
        assert_eq!(
            click_mode_visual(ClickMode::Nest, false).1,
            Some("click-mode-nest")
        );

        assert_eq!(
            modifier_state_after_key(
                gdk::Key::Control_L,
                gdk::ModifierType::empty(),
                true
            ),
            (true, false)
        );
        assert_eq!(
            modifier_state_after_key(
                gdk::Key::Control_L,
                gdk::ModifierType::CONTROL_MASK,
                false
            ),
            (false, false)
        );
        assert_eq!(
            modifier_state_after_key(
                gdk::Key::Alt_L,
                gdk::ModifierType::CONTROL_MASK,
                true
            ),
            (true, true)
        );

        let items = vec![1, 2, 3, 4, 5];
        assert_eq!(chip_range(&items, Some(&2), &4), vec![2, 3, 4]);
        assert_eq!(chip_range(&items, Some(&4), &2), vec![2, 3, 4]);
        assert_eq!(chip_range(&items, None, &3), vec![3]);
        assert_eq!(chip_range(&items, Some(&99), &3), vec![3]);
    }

    #[test]
    fn type_tab_supports_click_modes_shift_range_and_compound_remove() {
        crate::on_gtk_thread(|| {
            let (ctx, rx) = test_ctx_with_rx();
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));
            let side = Side::new(&ctx);
            side.show_types_tab();
            side.show_inspector(0, Vec::new(), 1);
            let ordered: Vec<TagType> = side
                .type_ctrl
                .chips
                .borrow()
                .iter()
                .map(|c| c.tag_type.clone())
                .collect();
            assert!(ordered.len() >= 3);
            let (t0, t1, t2) =
                (ordered[0].clone(), ordered[1].clone(), ordered[2].clone());

            side.sync_query_chips(&analyze_query_chips(&format!(
                "{t0}: & {t1}: | {t2}:"
            )));
            drain_msgs(&seen);
            side.simulate_type_click_mods(&t2, ClickMods::default());
            let msgs = drain_msgs(&seen);
            assert!(
                msgs.iter().any(|m| {
                    matches!(m, Msg::RemoveQueryOrType(ty) if *ty == t2)
                }),
                "{msgs:?}"
            );

            // Highlighted And chip removes itself; clicking unselected replaces.
            side.simulate_type_click_mods(&t0, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::RemoveQueryAndType(ty) if *ty == t0
            )));
            side.sync_query_chips(&analyze_query_chips(&format!("{t1}:")));
            side.simulate_type_click_mods(&t0, ClickMods::default());
            assert!(!side.type_ctrl.query_chips.borrow().has_non_or());
            drain_msgs(&seen);
            side.simulate_type_click_mods(&t0, ClickMods::default());
            let msgs = drain_msgs(&seen);
            assert!(
                msgs.iter().any(|m| {
                    matches!(m, Msg::ReplaceQueryTypes(ts) if ts.is_empty())
                }),
                "{msgs:?}"
            );

            side.sync_query_chips(&analyze_query_chips(STAR_QUERY));
            drain_msgs(&seen);
            side.simulate_type_click_mods(&t0, ClickMods::default());
            drain_msgs(&seen);
            side.simulate_type_click_mods(
                &t2,
                ClickMods {
                    shift: true,
                    ..Default::default()
                },
            );
            let msgs = drain_msgs(&seen);
            assert!(
                msgs.iter().any(|m| {
                    matches!(m, Msg::ReplaceQueryTypes(ts) if *ts == ordered[..=2])
                }),
                "{msgs:?}"
            );

            side.set_focused(true);
            drain_msgs(&seen);
            side.simulate_type_click_mods(&t0, ClickMods::default());
            side.simulate_type_click_mods(
                &t1,
                ClickMods {
                    ctrl: true,
                    ..Default::default()
                },
            );
            let msgs = drain_msgs(&seen);
            assert!(
                msgs.iter().any(|m| {
                    matches!(m, Msg::TypeSelectionChanged(ts) if *ts == vec![t0.clone(), t1.clone()])
                }),
                "{msgs:?}"
            );
        });
    }

    #[test]
    fn attached_height_cap_and_toggle_label_rules() {
        assert_eq!(attached_max_chips_height(600, 56), 144);
        assert_eq!(attached_max_chips_height(0, 56), 144);
        assert_eq!(attached_max_chips_height(120, 56), 1);
        assert_eq!(attached_max_chips_height(300, -10), 100);

        assert_eq!(attached_toggle_label(false, 0), None);
        assert_eq!(attached_toggle_label(true, 0), None);
        assert_eq!(
            attached_toggle_label(false, 7).as_deref(),
            Some("全て表示 (残り 7 件)")
        );
        assert_eq!(
            attached_toggle_label(true, 7).as_deref(),
            Some("折りたたむ")
        );
    }

    fn find_widget_by_name(
        root: &impl IsA<gtk::Widget>,
        name: &str,
    ) -> gtk::Widget {
        let mut stack = vec![root.upcast_ref::<gtk::Widget>().clone()];
        while let Some(w) = stack.pop() {
            if w.widget_name() == name {
                return w;
            }
            let mut cur = w.first_child();
            while let Some(child) = cur {
                cur = child.next_sibling();
                stack.push(child);
            }
        }
        panic!("widget {name} not found");
    }

    #[test]
    fn right_click_menus_and_type_sync_with_modifiers_work() {
        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let ctx = Ctx {
                tx,
                db,
                panel: panel.clone(),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));

            let side = Side::new(&ctx);
            overlay.set_child(Some(&side.inspector));
            let _win = crate::test_window(420, 620, &overlay);
            side.show_inspector(0, Vec::new(), 1);

            let mode_btn =
                find_widget_by_name(&side.inspector, "side-click-mode")
                    .downcast::<gtk::Button>()
                    .unwrap();
            let func_btn =
                find_widget_by_name(&side.inspector, "side-func-mode")
                    .downcast::<gtk::Button>()
                    .unwrap();

            // Open click mode menu directly via helper and verify column layout.
            side.open_click_mode_menu_for_test();
            assert!(panel.is_open());

            let grid = find_widget_by_name(&overlay, "click-mode-menu-grid")
                .downcast::<gtk::Grid>()
                .unwrap();
            let header_at = |col: i32| -> Option<String> {
                grid.child_at(col, 0)
                    .and_downcast::<gtk::Label>()
                    .map(|l| l.label().to_string())
            };
            assert_eq!(header_at(0).as_deref(), Some("表示"));
            assert_eq!(header_at(1).as_deref(), Some("Ctrl"));
            assert_eq!(header_at(2).as_deref(), Some("Alt"));
            assert!(grid.child_at(3, 0).is_none());
            assert_eq!(
                grid.child_at(0, 1).map(|w| w.widget_name().to_string()),
                Some("click-mode-cycle-replace".to_string())
            );
            assert_eq!(
                grid.child_at(1, 1).map(|w| w.widget_name().to_string()),
                Some("click-mode-ctrl-replace".to_string())
            );
            assert_eq!(
                grid.child_at(2, 1).map(|w| w.widget_name().to_string()),
                Some("click-mode-alt-replace".to_string())
            );
            let replace_name =
                find_widget_by_name(&overlay, "click-mode-name-replace")
                    .downcast::<gtk::Button>()
                    .unwrap();
            assert_eq!(
                grid.child_at(3, 1),
                Some(replace_name.clone().upcast::<gtk::Widget>())
            );
            assert!(replace_name.has_css_class("tag-chip-selected"));
            assert!(!replace_name.has_css_class("click-mode-radio-replace"));

            let nest_name =
                find_widget_by_name(&overlay, "click-mode-name-nest")
                    .downcast::<gtk::Button>()
                    .unwrap();
            nest_name.emit_clicked();
            assert!(!panel.is_open());
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));
            assert_eq!(side.tab(), SideTab::Types);

            side.open_click_mode_menu_for_test();
            let diff_cycle =
                find_widget_by_name(&overlay, "click-mode-cycle-diff")
                    .downcast::<gtk::CheckButton>()
                    .unwrap();
            let or_cycle = find_widget_by_name(&overlay, "click-mode-cycle-or")
                .downcast::<gtk::CheckButton>()
                .unwrap();
            let and_cycle =
                find_widget_by_name(&overlay, "click-mode-cycle-and")
                    .downcast::<gtk::CheckButton>()
                    .unwrap();
            let replace_cycle =
                find_widget_by_name(&overlay, "click-mode-cycle-replace")
                    .downcast::<gtk::CheckButton>()
                    .unwrap();
            assert!(!diff_cycle.is_active());
            diff_cycle.set_active(true);
            or_cycle.set_active(false);
            and_cycle.set_active(false);
            // Only replace and diff remain; unchecking diff leaves replace as sole item.
            diff_cycle.set_active(false);
            assert!(!replace_cycle.is_sensitive());

            let alt_nest = find_widget_by_name(&overlay, "click-mode-alt-nest")
                .downcast::<gtk::CheckButton>()
                .unwrap();
            alt_nest.set_active(true);
            let msgs = drain_msgs(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::UpdateClickModePrefs(p) if p.alt == ClickMode::Nest
            )));

            // Switch back to Replace via name click, then hold Alt to auto-activate Types.
            let replace_name =
                find_widget_by_name(&overlay, "click-mode-name-replace")
                    .downcast::<gtk::Button>()
                    .unwrap();
            replace_name.emit_clicked();
            assert_eq!(side.tab(), SideTab::Tags);
            side.set_modifier_keys_for_test(false, true);
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));
            assert_eq!(side.tab(), SideTab::Types);
            side.set_modifier_keys_for_test(false, false);
            assert!(mode_btn.label().is_none());
            let replace_icon = mode_btn
                .child()
                .and_downcast::<gtk::Image>()
                .expect("replace mode must show icon");
            assert_eq!(replace_icon.widget_name(), "click-replace-icon");
            assert!(replace_icon.has_css_class("icon-rotate-replace"));
            assert_eq!(side.tab(), SideTab::Tags);

            // Function menu selects Avg -> auto Types + chip label update + oneshot reset.
            side.open_func_mode_menu_for_test();
            assert!(panel.is_open());
            let avg_item = find_widget_by_name(&overlay, "func-mode-item-avg")
                .downcast::<gtk::Button>()
                .unwrap();
            avg_item.emit_clicked();
            assert!(!panel.is_open());
            assert_eq!(func_btn.label().as_deref(), Some("μ"));
            assert_eq!(side.tab(), SideTab::Types);
            assert_eq!(side.current_func(), QueryFunc::Avg);

            side.show_inspector(0, Vec::new(), 2);
            let first_type_lbl =
                side.type_ctrl.chips.borrow()[0].widget.label().to_string();
            assert!(first_type_lbl.starts_with("μ("), "{first_type_lbl}");

            side.add_cut_operand("sum(size:)".to_string());
            assert!(side.cut_type_box.is_visible());
            side.consume_func_oneshot();
            assert_eq!(side.current_func(), QueryFunc::Id);
            assert_eq!(side.tab(), SideTab::Tags);
        });
    }

    #[test]
    fn and_diff_nest_chip_click_emits_remove_msgs() {
        crate::on_gtk_thread(|| {
            let (ctx, rx) = test_ctx_with_rx();
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));
            let side = Side::new(&ctx);
            side.apply_click_mode_prefs(ClickModePrefs {
                cycle: vec![
                    ClickMode::Replace,
                    ClickMode::And,
                    ClickMode::Diff,
                    ClickMode::Nest,
                ],
                ctrl: ClickMode::Or,
                alt: ClickMode::And,
            });
            side.show_inspector(0, Vec::new(), 1);

            let mode_btn =
                find_widget_by_name(&side.inspector, "side-click-mode")
                    .downcast::<gtk::Button>()
                    .unwrap();
            let a = parse_tag("status:todo").unwrap();
            let b = parse_tag("status:done").unwrap();
            let proj = TagType::from("project");
            let ext = TagType::from("extension");

            // And mode: removes And or sole Or
            mode_btn.emit_clicked(); // -> And
            side.sync_query_chips(&analyze_query_chips(
                "status:todo & status:done",
            ));
            drain_msgs(&seen);
            side.simulate_tag_click_mods(&a, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::RemoveQueryAndTag(t) if *t == a
            )));

            side.sync_query_chips(&analyze_query_chips("status:todo"));
            drain_msgs(&seen);
            side.simulate_tag_click_mods(&a, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::ReplaceQueryTags(t) if t.is_empty()
            )));

            // Diff mode: removes Not tag/type
            mode_btn.emit_clicked(); // -> Diff
            side.sync_query_chips(&analyze_query_chips(
                "status:todo - status:done",
            ));
            drain_msgs(&seen);
            side.simulate_tag_click_mods(&b, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::RemoveQueryDiffTag(t) if *t == b
            )));

            side.sync_query_chips(&analyze_query_chips(
                "project: -: extension:",
            ));
            side.show_types_tab();
            side.show_inspector(0, Vec::new(), 1);
            drain_msgs(&seen);
            side.simulate_type_click_mods(&ext, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::RemoveQueryDiffType(t) if *t == ext
            )));

            // Nest mode: removes Nest type
            mode_btn.emit_clicked(); // -> Nest
            side.sync_query_chips(&analyze_query_chips(
                "project: &: (status:todo)",
            ));
            drain_msgs(&seen);
            side.simulate_type_click_mods(&proj, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::RemoveQueryNestType(t) if *t == proj
            )));
        });
    }

    #[test]
    fn func_mode_highlights_matching_func_chips_and_click_removes_func() {
        crate::on_gtk_thread(|| {
            let (ctx, rx) = test_ctx_with_rx();
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));
            let side = Side::new(&ctx);
            side.show_inspector(0, Vec::new(), 1);

            let func_btn =
                find_widget_by_name(&side.inspector, "side-func-mode")
                    .downcast::<gtk::Button>()
                    .unwrap();
            let todo = parse_tag("status:todo").unwrap();
            let done = parse_tag("status:done").unwrap();

            side.sync_query_chips(&analyze_query_chips(
                "status:todo | count(status:done)",
            ));
            let has_sel = |tag: &TypedTag| {
                side.tag_ctrl
                    .chips
                    .borrow()
                    .iter()
                    .find(|c| &c.tag == tag)
                    .unwrap()
                    .compact
                    .root
                    .has_css_class("tag-chip-selected")
            };
            assert!(has_sel(&todo));
            assert!(!has_sel(&done));

            func_btn.emit_clicked(); // -> n (Count)
            assert!(!has_sel(&todo));
            assert!(has_sel(&done));

            drain_msgs(&seen);
            side.simulate_tag_click_mods(&done, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::RemoveQueryFuncTag {
                    role: ChipQueryRole::Or,
                    func: QueryFunc::Count,
                    tag,
                } if *tag == done
            )));
            assert_eq!(side.current_func(), QueryFunc::Id);
            assert!(has_sel(&todo));
            assert!(!has_sel(&done));

            // Replace mode also removes And-role func chip instead of replacing.
            side.sync_query_chips(&analyze_query_chips(
                "status:todo & count(status:done)",
            ));
            func_btn.emit_clicked(); // -> Count
            drain_msgs(&seen);
            side.simulate_tag_click_mods(&done, ClickMods::default());
            assert!(drain_msgs(&seen).iter().any(|m| matches!(
                m,
                Msg::RemoveQueryFuncTag {
                    role: ChipQueryRole::And,
                    func: QueryFunc::Count,
                    tag,
                } if *tag == done
            )));
        });
    }

    #[test]
    fn func_button_glows_on_tag_drag_only_when_not_id() {
        crate::on_gtk_thread(|| {
            use crate::ui::dnd::{set_active_drag, Origin, Payload};

            let ctx = test_ctx();
            let side = Side::new(&ctx);
            let func_btn =
                find_widget_by_name(&side.inspector, "side-func-mode")
                    .downcast::<gtk::Button>()
                    .unwrap();
            let tag = Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Library,
            );

            assert_eq!(side.current_func(), QueryFunc::Id);
            set_active_drag(Some(tag.clone()));
            assert!(!func_btn.has_css_class("func-drop-ready"));
            set_active_drag(None);

            func_btn.emit_clicked();
            assert_eq!(side.current_func(), QueryFunc::Count);
            set_active_drag(Some(tag));
            assert!(func_btn.has_css_class("func-drop-ready"));
            set_active_drag(None);
            assert!(!func_btn.has_css_class("func-drop-ready"));
        });
    }

    #[test]
    fn type_toggle_symbolic_icon_svg_has_baked_rotation() {
        let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resource/icon/typedtag-type-symbolic.svg");
        let svg = std::fs::read_to_string(&svg_path)
            .expect("typedtag-type-symbolic.svg must exist");
        assert!(!svg.contains("transform="), "{svg}");
        assert!(svg.contains("<path"), "{svg}");
    }

    #[test]
    fn type_toggle_outline_svg_is_filled_evenodd_with_baked_rotation() {
        let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resource/icon/typedtag-type-outline-symbolic.svg");
        let svg = std::fs::read_to_string(&svg_path)
            .expect("typedtag-type-outline-symbolic.svg must exist");
        assert!(!svg.contains("transform="), "{svg}");
        assert!(!svg.contains("fill=\"none\""), "{svg}");
        assert!(!svg.contains("stroke="), "{svg}");
        assert!(svg.contains("fill-rule=\"evenodd\""), "{svg}");
        assert!(svg.contains("<path"), "{svg}");
        crate::on_gtk_thread(move || {
            use relm4::gtk::{self, gio};

            let paintable = gtk::IconPaintable::for_file(
                &gio::File::for_path(&svg_path),
                32,
                1,
            );
            assert!(paintable.file().is_some());
        });
    }
}
