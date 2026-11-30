use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::graphene;
use relm4::gtk::prelude::*;
use ttfm::edit::EditStrategy;
use ttfm::{TagType, TypedTag};

use super::dnd::{self, Origin, Payload, Zone};
use super::identicon::{label_identicon_widget, CompactTagChip};
use super::{
    button, clear, context_menu, on_click, scrolled, set_class,
    stack_icon_widget, tag_menu, type_menu, Ctx, Tx,
};
use crate::app::Msg;
use crate::model::db::{TagCursor, TagFilter, TAG_PAGE};
use crate::model::identicon::{
    is_always_icon_type, plan_label_compaction, should_compact_single,
    CompactSlot,
};
use crate::model::query::{ChipQueryRole, QueryChipStates};
use crate::model::stage::{
    is_collapsed_stage_visible, rects_overlap, stage_temp_rank_class,
    visible_stage_chip_count, ChipSelection, Rect, StageEntry, StageId,
    StageShelf, Staged, TagSelection, TypeSelection,
};
use crate::model::tags::{
    can_untag, definable_tag, definable_type, format_tag_display,
    format_tag_label, format_tags_for_clipboard, is_editable, strategy_of,
    tags_definition_query, types_definition_query,
};

const TAGS: &str = "tags";
const TYPES: &str = "types";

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
    Types,
    Bottom,
    SystemOpened,
}

#[derive(Clone)]
struct ChipEntry {
    tag: TypedTag,
    compact: CompactTagChip,
    base_class: &'static str,
}

struct Listing {
    flow: gtk::FlowBox,
    more: gtk::Button,
    next: Cell<Option<TagCursor>>,
    started: Cell<bool>,
    loaded_for: RefCell<Option<(u64, TagFilter)>>,
    chips: RefCell<Vec<ChipEntry>>,
}

impl Listing {
    fn new(ctx: &Ctx, list: TagList) -> Self {
        let more = button("さらに表示", &ctx.tx, Msg::MoreTags(list));
        more.set_halign(gtk::Align::Start);
        more.set_visible(false);
        Self {
            flow: chip_flow(),
            more,
            next: Cell::new(None),
            started: Cell::new(false),
            loaded_for: RefCell::new(None),
            chips: RefCell::new(Vec::new()),
        }
    }

    fn reset(&self) {
        self.flow.remove_all();
        self.more.set_visible(false);
        self.next.set(None);
        self.started.set(false);
        self.chips.borrow_mut().clear();
    }

    fn is_stale(&self, key: &(u64, TagFilter)) -> bool {
        self.loaded_for.borrow().as_ref() != Some(key)
    }

    fn renew(&self, key: (u64, TagFilter)) {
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
struct Finder {
    root: gtk::Box,
    kind: gtk::Entry,
    label: gtk::Entry,
    clear: gtk::Button,
}

const TYPING_PAUSE: Duration = Duration::from_millis(100);

fn finder_entry(
    tx: &Tx,
    pending: &Rc<RefCell<Option<glib::SourceId>>>,
) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("*"));
    entry.set_hexpand(true);
    entry.add_css_class("finder-entry");
    let (typed, pending) = (tx.clone(), pending.clone());
    entry.connect_changed(move |_| {
        if let Some(waiting) = pending.take() {
            waiting.remove();
        }
        let (typed, done) = (typed.clone(), pending.clone());
        let waiting = glib::timeout_add_local_once(TYPING_PAUSE, move || {
            done.take();
            typed.emit(Msg::Refresh);
        });
        pending.replace(Some(waiting));
    });
    entry
}

fn typed_text(entry: &gtk::Entry) -> String {
    match entry.text().trim() {
        "*" => String::new(),
        text => text.to_string(),
    }
}

impl Finder {
    fn new(tx: &Tx) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("finder-box");
        root.set_tooltip_text(Some("絞り込み (無ければ追加できます)"));
        let lens = gtk::Image::from_icon_name("system-search-symbolic");
        lens.add_css_class("finder-lens");
        let pending = Rc::new(RefCell::new(None));
        let (kind, label) =
            (finder_entry(tx, &pending), finder_entry(tx, &pending));
        kind.set_tooltip_text(Some("Type"));
        label.set_tooltip_text(Some("Label"));
        let colon = gtk::Label::new(Some(":"));
        colon.add_css_class("finder-colon");
        let clear = gtk::Button::from_icon_name("edit-clear-symbolic");
        clear.add_css_class("flat");
        clear.set_tooltip_text(Some("入力を消す"));
        clear.set_opacity(0.0);
        clear.set_sensitive(false);
        root.append(&lens);
        root.append(&kind);
        root.append(&colon);
        root.append(&label);
        root.append(&clear);
        let finder = Self {
            root,
            kind,
            label,
            clear,
        };
        let clearing = finder.clone();
        finder.clear.connect_clicked(move |_| clearing.reset());
        finder
    }

    fn reset(&self) {
        self.kind.set_text("");
        self.label.set_text("");
    }

    fn filter(&self, tab: SideTab) -> TagFilter {
        let label = match tab {
            SideTab::Types => String::new(),
            _ => typed_text(&self.label),
        };
        TagFilter::new(&typed_text(&self.kind), &label)
    }

    fn sync(&self, tab: SideTab) {
        self.label.set_sensitive(tab != SideTab::Types);
        let typed =
            !self.kind.text().is_empty() || !self.label.text().is_empty();
        self.clear.set_opacity(if typed { 1.0 } else { 0.0 });
        self.clear.set_sensitive(typed);
    }
}

fn replaced<T: PartialEq>(shown: &RefCell<T>, next: T) -> bool {
    let changed = *shown.borrow() != next;
    if changed {
        shown.replace(next);
    }
    changed
}

fn chip_flow() -> gtk::FlowBox {
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_max_children_per_line(3);
    flow.set_row_spacing(6);
    flow.set_column_spacing(6);
    flow.set_valign(gtk::Align::Start);
    flow.set_halign(gtk::Align::Start);
    flow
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
) {
    let selected = role == Some(ChipQueryRole::Or);
    set_class(widget, "tag-chip-selected", selected);
    set_class(widget, base_class, !selected);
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
}

trait SelectableChip<T> {
    fn key(&self) -> &T;
    fn widget(&self) -> &gtk::Widget;
    fn set_visual(&self, role: Option<ChipQueryRole>);
}

impl SelectableChip<TypedTag> for ChipEntry {
    fn key(&self) -> &TypedTag {
        &self.tag
    }

    fn widget(&self) -> &gtk::Widget {
        self.compact.root.upcast_ref()
    }

    fn set_visual(&self, role: Option<ChipQueryRole>) {
        apply_chip_visual(
            self.compact.root.upcast_ref(),
            self.base_class,
            role,
        );
    }
}

#[derive(Clone)]
struct TypeChipEntry {
    tag_type: TagType,
    widget: gtk::Label,
}

impl SelectableChip<TagType> for TypeChipEntry {
    fn key(&self) -> &TagType {
        &self.tag_type
    }

    fn widget(&self) -> &gtk::Widget {
        self.widget.upcast_ref()
    }

    fn set_visual(&self, role: Option<ChipQueryRole>) {
        apply_chip_visual(self.widget.upcast_ref(), "tag-chip", role);
    }
}

fn sync_chip_classes<T: Clone + PartialEq, C: SelectableChip<T>>(
    chips: &[C],
    selection: &ChipSelection<T>,
    focus_active: bool,
    query_role: impl Fn(&T) -> Option<ChipQueryRole>,
) {
    for entry in chips {
        let key = entry.key();
        let role = if selection.contains(key) {
            Some(ChipQueryRole::Or)
        } else if !focus_active {
            query_role(key).filter(|r| *r != ChipQueryRole::Or)
        } else {
            None
        };
        entry.set_visual(role);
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

fn visible_tags(chips: &[ChipEntry]) -> Vec<TypedTag> {
    chips.iter().map(|entry| entry.tag.clone()).collect()
}

fn attached_types_from_tags(
    tags: &[(TypedTag, usize)],
    type_filter: &str,
) -> Vec<TagType> {
    let mut types = Vec::new();
    for (tag, _) in tags {
        let kind = tag.tag_type();
        let name = kind.to_string();
        if name.eq_ignore_ascii_case("null") || !name.contains(type_filter) {
            continue;
        }
        if !types.contains(&kind) {
            types.push(kind);
        }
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
    fn begin_drag(&self, ctrl_mod: bool);
    fn update_drag(&self, rect: Rect, overlay: &gtk::Overlay);
    fn finish_drag(&self);
}

#[derive(Clone)]
struct TagSelectionController {
    ctx: Ctx,
    selection: Rc<RefCell<TagSelection>>,
    last_emitted: Rc<RefCell<Vec<TypedTag>>>,
    chips: Rc<RefCell<Vec<ChipEntry>>>,
    attached_keys: Rc<RefCell<Vec<TypedTag>>>,
    focus_active: Rc<Cell<bool>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
}

impl TagSelectionController {
    fn sync_styles(&self) {
        let query = self.query_chips.borrow();
        sync_chip_classes(
            &*self.chips.borrow(),
            &self.selection.borrow(),
            self.focus_active.get(),
            |tag| query.tag_role(tag),
        );
    }

    fn notify_selection(&self) {
        let tags = self.selection.borrow().items().to_vec();
        if *self.last_emitted.borrow() != tags {
            *self.last_emitted.borrow_mut() = tags.clone();
            self.ctx.tx.emit(Msg::TagSelectionChanged(tags));
        }
    }

    fn commit_selection(&self) {
        if self.focus_active.get() {
            self.notify_selection();
            return;
        }
        let tags = self.selection.borrow().items().to_vec();
        *self.last_emitted.borrow_mut() = tags.clone();
        self.ctx.tx.emit(Msg::ReplaceQueryTags(tags));
    }

    fn apply_query_chips(&self) {
        let or_tags = self.query_chips.borrow().or_tags.clone();
        self.selection.borrow_mut().set_items(or_tags.clone());
        *self.last_emitted.borrow_mut() = or_tags;
        self.sync_styles();
    }

    fn clear_focus_selection(&self) {
        self.selection.borrow_mut().clear();
        self.last_emitted.borrow_mut().clear();
        self.sync_styles();
    }

    fn retain_visible(&self) {
        if self.focus_active.get() {
            let visible = visible_tags(&self.chips.borrow());
            self.selection.borrow_mut().retain_in(&visible);
            self.sync_styles();
            self.notify_selection();
        } else {
            self.sync_styles();
        }
    }

    fn handle_chip_click(&self, tag: TypedTag, ctrl: bool) {
        if self.selection.borrow().contains(&tag) {
            self.selection.borrow_mut().remove(&tag);
            self.sync_styles();
            self.commit_selection();
            return;
        }
        if ctrl {
            self.ctx.tx.emit(Msg::AppendQueryTags(vec![tag]));
            return;
        }
        self.selection.borrow_mut().select_single(tag);
        self.sync_styles();
        self.commit_selection();
    }

    fn clear_selection(&self) {
        self.selection.borrow_mut().clear();
        self.sync_styles();
        self.commit_selection();
    }
}

#[derive(Clone)]
struct TagRubberband {
    base: Rc<RefCell<Vec<TypedTag>>>,
    ctrl: TagSelectionController,
}

impl RubberbandTarget for TagRubberband {
    fn selection_is_empty(&self) -> bool {
        self.ctrl.selection.borrow().is_empty()
    }

    fn clear_selection(&self) {
        self.ctrl.clear_selection();
    }

    fn begin_drag(&self, ctrl_mod: bool) {
        let base = if ctrl_mod {
            self.ctrl.selection.borrow().items().to_vec()
        } else {
            Vec::new()
        };
        *self.base.borrow_mut() = base;
    }

    fn update_drag(&self, rect: Rect, overlay: &gtk::Overlay) {
        let hits = drag_hits(&*self.ctrl.chips.borrow(), rect, overlay);
        self.ctrl
            .selection
            .borrow_mut()
            .set_from_drag(&self.base.borrow(), &hits);
        self.ctrl.sync_styles();
    }

    fn finish_drag(&self) {
        self.ctrl.commit_selection();
    }
}

#[derive(Clone)]
struct TypeSelectionController {
    ctx: Ctx,
    selection: Rc<RefCell<TypeSelection>>,
    last_emitted: Rc<RefCell<Vec<TagType>>>,
    base: Rc<RefCell<Vec<TagType>>>,
    chips: Rc<RefCell<Vec<TypeChipEntry>>>,
    focus_active: Rc<Cell<bool>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
}

impl TypeSelectionController {
    fn sync_styles(&self) {
        let query = self.query_chips.borrow();
        sync_chip_classes(
            &*self.chips.borrow(),
            &self.selection.borrow(),
            self.focus_active.get(),
            |tag_type| query.type_role(tag_type),
        );
    }

    fn notify_selection(&self) {
        let types = self.selection.borrow().items().to_vec();
        if *self.last_emitted.borrow() != types {
            *self.last_emitted.borrow_mut() = types.clone();
            self.ctx.tx.emit(Msg::TypeSelectionChanged(types));
        }
    }

    fn commit_selection(&self) {
        if self.focus_active.get() {
            self.notify_selection();
            return;
        }
        let types = self.selection.borrow().items().to_vec();
        *self.last_emitted.borrow_mut() = types.clone();
        self.ctx.tx.emit(Msg::ReplaceQueryTypes(types));
    }

    fn apply_query_chips(&self) {
        let or_types = self.query_chips.borrow().or_types.clone();
        self.selection.borrow_mut().set_items(or_types.clone());
        *self.last_emitted.borrow_mut() = or_types;
        self.sync_styles();
    }

    fn clear_focus_selection(&self) {
        self.selection.borrow_mut().clear();
        self.last_emitted.borrow_mut().clear();
        self.sync_styles();
    }

    fn retain_visible(&self) {
        if self.focus_active.get() {
            let visible: Vec<TagType> = self
                .chips
                .borrow()
                .iter()
                .map(|entry| entry.tag_type.clone())
                .collect();
            self.selection.borrow_mut().retain_in(&visible);
            self.sync_styles();
            self.notify_selection();
        } else {
            self.sync_styles();
        }
    }

    fn handle_chip_click(&self, tag_type: TagType, ctrl: bool) {
        if self.selection.borrow().contains(&tag_type) {
            self.selection.borrow_mut().remove(&tag_type);
            self.sync_styles();
            self.commit_selection();
            return;
        }
        if ctrl {
            self.ctx
                .tx
                .emit(Msg::AppendQuery("&".into(), format!("{tag_type}:")));
            return;
        }
        self.selection.borrow_mut().select_single(tag_type);
        self.sync_styles();
        self.commit_selection();
    }

    fn clear_selection(&self) {
        self.selection.borrow_mut().clear();
        self.sync_styles();
        self.commit_selection();
    }
}

impl RubberbandTarget for TypeSelectionController {
    fn selection_is_empty(&self) -> bool {
        self.selection.borrow().is_empty()
    }

    fn clear_selection(&self) {
        TypeSelectionController::clear_selection(self);
    }

    fn begin_drag(&self, ctrl_mod: bool) {
        let base = if ctrl_mod {
            self.selection.borrow().items().to_vec()
        } else {
            Vec::new()
        };
        *self.base.borrow_mut() = base;
    }

    fn update_drag(&self, rect: Rect, overlay: &gtk::Overlay) {
        let hits = drag_hits(&*self.chips.borrow(), rect, overlay);
        self.selection
            .borrow_mut()
            .set_from_drag(&self.base.borrow(), &hits);
        self.sync_styles();
    }

    fn finish_drag(&self) {
        self.commit_selection();
    }
}

fn current_tab(tabs: &gtk::Stack) -> SideTab {
    match tabs.visible_child_name().as_deref() {
        Some(TYPES) => SideTab::Types,
        _ => SideTab::Tags,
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
    let (captured, sel_press, tag_press, tx_press) = (
        mods.clone(),
        ctrl.selection.clone(),
        tag.clone(),
        ctrl.ctx.tx.clone(),
    );
    click.connect_pressed(move |gesture, _, _, _| {
        captured.set(gesture.current_event_state());
        let targets = sel_press.borrow().drag_targets(&tag_press);
        tx_press.emit(Msg::StageTempTags(targets));
    });
    let (ctrl_c, tag_c) = (ctrl.clone(), tag.clone());
    click.connect_released(move |_, _, _, _| {
        let ctrl_mod = mods.get().contains(gdk::ModifierType::CONTROL_MASK);
        ctrl_c.handle_chip_click(tag_c.clone(), ctrl_mod);
    });
    root.add_controller(click);

    let (sel_drag, attached_drag, tag_drag, text_drag) = (
        ctrl.selection.clone(),
        ctrl.attached_keys.clone(),
        tag.clone(),
        format_tag_display(tag),
    );
    dnd::drag_source(root, move |_| {
        let targets = sel_drag.borrow().drag_targets(&tag_drag);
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
    trash: gtk::Button,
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

        let trash = gtk::Button::from_icon_name("user-trash-symbolic");
        trash.set_valign(gtk::Align::Center);
        trash.set_tooltip_text(Some("ゴミ箱 (D&Dで削除 / クリックで選択削除)"));
        on_click(&trash, tx, Msg::ToggleTrash);
        dnd::drop_target(&trash, tx, || Zone::Trash);

        bar.append(&toggle);
        bar.append(&collapsed_scroll);
        bar.append(&search_box);
        bar.append(&trash);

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
            trash,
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
                always_compact = !lbl_text.is_empty()
                    && prefix.as_deref().is_some_and(is_always_icon_type);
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
                menu.append(&panel.button(
                    "アイテムとして表示",
                    tx,
                    Msg::SetQuery(query.clone()),
                ));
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

    fn show(self: &Rc<Self>, shelf: &StageShelf, trash_mode: bool) {
        set_class(&self.trash, "trash-active", trash_mode);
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

pub struct Side {
    pub inspector: gtk::Box,
    pub stage: gtk::Box,
    ctx: Ctx,
    tabs: gtk::Stack,
    selected_tag_box: gtk::Box,
    selected_tag_section: gtk::Expander,
    attached: gtk::FlowBox,
    attached_chips: RefCell<Vec<ChipEntry>>,
    create_attach: AddButton,
    selected_type_box: gtk::Box,
    selected_type_section: gtk::Expander,
    attached_types: gtk::FlowBox,
    attached_type_chips: RefCell<Vec<TypeChipEntry>>,
    attached_type_keys: RefCell<Vec<TagType>>,
    library_type_chips: RefCell<Vec<TypeChipEntry>>,
    finder: Finder,
    create_tag: AddButton,
    create_type: AddButton,
    tags: Listing,
    system: Listing,
    system_section: gtk::Expander,
    types: Listing,
    shown_attached: RefCell<(usize, Vec<(TypedTag, usize)>)>,
    shown_attached_types: RefCell<(usize, Vec<TagType>)>,
    epoch: Cell<u64>,
    tags_scroll: gtk::ScrolledWindow,
    tags_width: Rc<Cell<i32>>,
    focus_active: Rc<Cell<bool>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
    tag_ctrl: TagSelectionController,
    type_ctrl: TypeSelectionController,
    stage_pane: Rc<StagePane>,
}

fn wire_tab_query_gestures(
    tab: &gtk::Widget,
    ctx: &Ctx,
    query: &'static str,
    label: &str,
) {
    tab.set_tooltip_text(Some(&format!(
        "{label} (長押しで「{query}」検索 / クエリバーへドラッグで & 追加)"
    )));
    let long_press = gtk::GestureLongPress::new();
    long_press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let tx = ctx.tx.clone();
    long_press.connect_pressed(move |gesture, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        tx.emit(Msg::SetQuery(query.to_string()));
    });
    tab.add_controller(long_press);
    dnd::drag_source(tab, move |_| {
        let payload = Payload::Operand(query.to_string());
        Some((query.to_string(), dnd::provider(payload, &[])))
    });
}

fn selected_tags_heading(targets: usize, shown: usize) -> String {
    format!("対象: {targets} 件・{shown} タグ (灰色は編集不可)")
}

fn selected_types_heading(targets: usize, shown: usize) -> String {
    format!("対象: {targets} 件・{shown} Type")
}

impl Side {
    pub fn new(ctx: &Ctx) -> Self {
        let tx = &ctx.tx;
        let attached = chip_flow();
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

        let attached_types = chip_flow();
        attached_types.set_margin_top(6);
        let selected_type_section = gtk::Expander::new(None);
        selected_type_section.set_widget_name("selected-types-expander");
        selected_type_section.set_expanded(true);
        selected_type_section.set_child(Some(&attached_types));
        let selected_type_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        selected_type_box.set_widget_name("selected-types-frame");
        selected_type_box.add_css_class("selected-tags-frame");
        selected_type_box.set_visible(false);
        selected_type_box.append(&selected_type_section);

        let tags = Listing::new(ctx, TagList::User);
        let system = Listing::new(ctx, TagList::System);
        let types = Listing::new(ctx, TagList::Types);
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

        let tabs = gtk::Stack::new();
        let tags_scroll = page(&[
            selected_tag_box.upcast_ref(),
            create_tag.button.upcast_ref(),
            tags.flow.upcast_ref(),
            tags.more.upcast_ref(),
            system_section.upcast_ref(),
        ]);
        load_at_bottom(&tags_scroll, ctx, TagList::Bottom);
        let kinds = page(&[
            selected_type_box.upcast_ref(),
            create_type.button.upcast_ref(),
            types.flow.upcast_ref(),
            types.more.upcast_ref(),
        ]);
        load_at_bottom(&kinds, ctx, TagList::Types);

        let focus_active = Rc::new(Cell::new(false));
        let query_chips = Rc::new(RefCell::new(QueryChipStates::default()));
        let tag_ctrl = TagSelectionController {
            ctx: ctx.clone(),
            selection: Rc::new(RefCell::new(TagSelection::default())),
            last_emitted: Rc::default(),
            chips: Rc::new(RefCell::new(Vec::new())),
            attached_keys: Rc::new(RefCell::new(Vec::new())),
            focus_active: focus_active.clone(),
            query_chips: query_chips.clone(),
        };
        let type_ctrl = TypeSelectionController {
            ctx: ctx.clone(),
            selection: Rc::new(RefCell::new(TypeSelection::default())),
            last_emitted: Rc::default(),
            base: Rc::default(),
            chips: Rc::default(),
            focus_active: focus_active.clone(),
            query_chips: query_chips.clone(),
        };

        let tags_page = attach_rubberband(
            &tags_scroll,
            TagRubberband {
                base: Rc::default(),
                ctrl: tag_ctrl.clone(),
            },
        );
        let kinds_page = attach_rubberband(&kinds, type_ctrl.clone());
        let tags_width = Rc::new(Cell::new(0));
        wire_wrap_compaction(&tags_scroll, &tag_ctrl.chips, &tags_width);
        let (sc_exp, ch_exp, lw_exp) = (
            tags_scroll.clone(),
            tag_ctrl.chips.clone(),
            tags_width.clone(),
        );
        selected_tag_section.connect_expanded_notify(move |section| {
            if section.is_expanded() {
                sync_wrap_compaction(&sc_exp, &ch_exp.borrow(), &lw_exp, true);
            }
        });
        tabs.add_titled(&tags_page, Some(TAGS), "Tag");
        tabs.add_titled(&kinds_page, Some(TYPES), "Type");
        tabs.set_visible_child_name(TAGS);

        let (switched, focus_tab, tab_ctrl, tab_type_ctrl) = (
            tx.clone(),
            focus_active.clone(),
            tag_ctrl.clone(),
            type_ctrl.clone(),
        );
        tabs.connect_visible_child_name_notify(move |_| {
            if focus_tab.get() {
                tab_ctrl.clear_selection();
                tab_type_ctrl.clear_selection();
            }
            switched.emit(Msg::Refresh);
        });

        let switcher = gtk::StackSwitcher::new();
        switcher.set_stack(Some(&tabs));
        let tags_tab =
            switcher.first_child().expect("tags tab button must exist");
        let types_tab = tags_tab
            .next_sibling()
            .expect("types tab button must exist");
        wire_tab_query_gestures(&tags_tab, ctx, "tag:*", "Tag");
        wire_tab_query_gestures(&types_tab, ctx, "type:*", "Type");
        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 6);
        inspector.set_size_request(280, -1);
        inspector.set_margin_start(12);
        finder.root.set_margin_top(6);
        inspector.append(&finder.root);
        inspector.append(&switcher);
        inspector.append(&tabs);
        dnd::drop_target(&inspector, tx, || Zone::Side);

        let stage_pane = StagePane::new(ctx);
        Self {
            inspector,
            stage: stage_pane.root.clone(),
            ctx: ctx.clone(),
            tabs,
            selected_tag_box,
            selected_tag_section,
            attached,
            attached_chips: RefCell::default(),
            create_attach,
            selected_type_box,
            selected_type_section,
            attached_types,
            attached_type_chips: RefCell::default(),
            attached_type_keys: RefCell::default(),
            library_type_chips: RefCell::default(),
            finder,
            create_tag,
            create_type,
            tags,
            system,
            system_section,
            types,
            shown_attached: RefCell::default(),
            shown_attached_types: RefCell::default(),
            epoch: Cell::new(0),
            tags_scroll,
            tags_width,
            focus_active,
            query_chips,
            tag_ctrl,
            type_ctrl,
            stage_pane,
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focus_active.get()
    }

    pub fn set_focused(&self, focused: bool) {
        if self.focus_active.replace(focused) == focused {
            return;
        }
        if focused {
            self.tag_ctrl.clear_focus_selection();
            self.type_ctrl.clear_focus_selection();
        } else {
            self.selected_tag_section.set_expanded(true);
            self.selected_type_section.set_expanded(true);
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        }
    }

    pub fn sync_query_chips(&self, states: &QueryChipStates) {
        *self.query_chips.borrow_mut() = states.clone();
        if !self.focus_active.get() {
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        }
    }

    pub fn bind_stage_container(&self, container: &impl IsA<gtk::Widget>) {
        self.stage_pane.bind_container(container);
    }

    #[cfg(test)]
    pub(crate) fn is_stage_expanded(&self) -> bool {
        self.stage_pane.expanded.get()
    }

    pub fn tab(&self) -> SideTab {
        current_tab(&self.tabs)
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

    fn show_create_buttons(
        &self,
        attached: &[(TypedTag, usize)],
        targets: usize,
        epoch: u64,
    ) {
        let tag_filter = self.finder.filter(SideTab::Tags);
        let wanted_tag =
            format!("{}:{}", tag_filter.kind(), tag_filter.label());
        let can_attach = can_attach_wanted(&wanted_tag, attached, targets);
        self.create_attach.set_state(&wanted_tag, can_attach);
        self.create_tag.update(&wanted_tag, epoch, |text| {
            definable_tag(text).is_ok_and(|tag| !self.ctx.db.knows_tag(&tag))
        });

        let type_filter = self.finder.filter(SideTab::Types);
        let wanted_type = type_filter.kind().to_string();
        self.create_type.update(&wanted_type, epoch, |text| {
            definable_type(text)
                .is_ok_and(|kind| !self.ctx.db.knows_type(&kind))
        });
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
        let attached = selectable_tag_chip(
            Some(&prefix),
            &label_text,
            suffix.as_deref(),
            &text,
            &text,
            base_class,
            tag,
            Origin::Inspector,
            &self.tag_ctrl,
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
        });
    }

    fn library_chip(&self, list: &Listing, tag: &TypedTag) {
        let prefix = format!("{}:", tag.tag_type());
        let label_text = format_tag_label(tag);
        let text = format_tag_display(tag);
        let known = selectable_tag_chip(
            Some(&prefix),
            &label_text,
            None,
            &text,
            &text,
            "tag-chip",
            tag,
            Origin::Library,
            &self.tag_ctrl,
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
        });
    }

    fn type_chip(
        &self,
        flow: &gtk::FlowBox,
        tag_type: &TagType,
    ) -> TypeChipEntry {
        let strategy = match strategy_of(tag_type) {
            Some(EditStrategy::Replace) => "set",
            Some(EditStrategy::Append) => "append",
            Some(_) => "auto",
            None => "固定",
        };
        let label =
            tag_chip_label(&format!("{tag_type} ({strategy})"), "tag-chip");
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
        let (captured, sel_press, tx_press, kind_press) = (
            mods.clone(),
            self.type_ctrl.selection.clone(),
            self.ctx.tx.clone(),
            tag_type.clone(),
        );
        click.connect_pressed(move |gesture, _, _, _| {
            captured.set(gesture.current_event_state());
            let targets = sel_press.borrow().drag_targets(&kind_press);
            tx_press.emit(Msg::StageTempTypes(targets));
        });
        let (ctrl_rel, kind_rel) = (self.type_ctrl.clone(), tag_type.clone());
        click.connect_released(move |_, _, _, _| {
            let ctrl_mod = mods.get().contains(gdk::ModifierType::CONTROL_MASK);
            ctrl_rel.handle_chip_click(kind_rel.clone(), ctrl_mod);
        });
        label.add_controller(click);
        type_menu(&label, &self.ctx, tag_type.clone());
        let (sel_drag, kind_drag) =
            (self.type_ctrl.selection.clone(), tag_type.clone());
        dnd::drag_source(&label, move |_| {
            let targets = sel_drag.borrow().drag_targets(&kind_drag);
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
            widget: label,
        }
    }

    fn load_tags(&self, list: &Listing, system: bool) {
        let filter = self.finder.filter(SideTab::Tags);
        let excluded = self.tag_ctrl.attached_keys.borrow();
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

    fn load_types(&self) {
        let filter = self.finder.filter(SideTab::Types);
        let excluded = self.attached_type_keys.borrow();
        let mut added = 0usize;
        while added < TAG_PAGE {
            let Some(from) = self.types.cursor() else {
                return;
            };
            let page = self.ctx.db.type_page(filter.kind(), from);
            for kind in page.entries.iter().filter(|k| !excluded.contains(k)) {
                let entry = self.type_chip(&self.types.flow, kind);
                self.library_type_chips.borrow_mut().push(entry);
                added += 1;
            }
            self.types.loaded(page.next);
            if page.next.is_none() {
                break;
            }
        }
    }

    fn key(&self, tab: SideTab) -> (u64, TagFilter) {
        (self.epoch.get(), self.finder.filter(tab))
    }

    fn fresh(&self, list: &Listing, tab: SideTab) -> bool {
        let key = self.key(tab);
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
        all.extend(self.library_type_chips.borrow().iter().cloned());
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
        match self.tab() {
            SideTab::Tags => {
                let mut rebuilt = false;
                if self.fresh(&self.tags, SideTab::Tags) {
                    rebuilt = true;
                    self.load_tags(&self.tags, false);
                }
                let open = self.system_section.is_expanded();
                if open && self.fresh(&self.system, SideTab::Tags) {
                    rebuilt = true;
                    self.load_tags(&self.system, true);
                }
                if rebuilt {
                    self.rebuild_tag_chips();
                    self.tag_ctrl.retain_visible();
                    self.sync_tag_compaction();
                }
            }
            SideTab::Types => {
                if self.fresh(&self.types, SideTab::Types) {
                    self.library_type_chips.borrow_mut().clear();
                    self.load_types();
                    self.rebuild_type_chips();
                    self.type_ctrl.retain_visible();
                }
            }
        }
    }

    pub fn load_more(&self, list: TagList) {
        let system_open = self.system_section.is_expanded();
        let mut loaded = false;
        match list {
            TagList::User => {
                self.load_tags(&self.tags, false);
                loaded = true;
            }
            TagList::System => {
                self.load_tags(&self.system, true);
                loaded = true;
            }
            TagList::Types => {
                self.load_types();
                self.rebuild_type_chips();
                self.type_ctrl.retain_visible();
            }
            TagList::Bottom if self.tags.cursor().is_some() => {
                self.load_tags(&self.tags, false);
                loaded = true;
            }
            TagList::Bottom if system_open => {
                self.load_tags(&self.system, true);
                loaded = true;
            }
            TagList::SystemOpened => self.show_lists(),
            TagList::Bottom => {}
        }
        if loaded {
            self.rebuild_tag_chips();
            self.tag_ctrl.sync_styles();
            self.sync_tag_compaction();
        }
    }

    fn sync_attached_tags(&self, targets: usize, tags: &[(TypedTag, usize)]) {
        self.selected_tag_box.set_visible(targets > 0);
        let filter = self.finder.filter(SideTab::Tags);
        let filtered: Vec<(TypedTag, usize)> = if targets == 0 {
            Vec::new()
        } else {
            tags.iter()
                .filter(|(tag, _)| filter.admits(tag))
                .cloned()
                .collect()
        };
        let heading = selected_tags_heading(targets, filtered.len());
        self.selected_tag_section.set_label(Some(&heading));
        if !replaced(&self.shown_attached, (targets, filtered.clone())) {
            return;
        }
        self.attached.remove_all();
        self.attached_chips.borrow_mut().clear();
        for (tag, count) in &filtered {
            self.attached_chip(tag, *count, targets);
        }
        let next_keys: Vec<TypedTag> =
            filtered.iter().map(|(tag, _)| tag.clone()).collect();
        if *self.tag_ctrl.attached_keys.borrow() != next_keys {
            *self.tag_ctrl.attached_keys.borrow_mut() = next_keys;
            self.tags.invalidate();
            self.system.invalidate();
        }
        self.rebuild_tag_chips();
        self.tag_ctrl.retain_visible();
        self.sync_tag_compaction();
    }

    fn sync_attached_types(&self, targets: usize, tags: &[(TypedTag, usize)]) {
        self.selected_type_box.set_visible(targets > 0);
        let filter = self.finder.filter(SideTab::Types);
        let filtered = if targets == 0 {
            Vec::new()
        } else {
            attached_types_from_tags(tags, filter.kind())
        };
        let heading = selected_types_heading(targets, filtered.len());
        self.selected_type_section.set_label(Some(&heading));
        if !replaced(&self.shown_attached_types, (targets, filtered.clone())) {
            return;
        }
        self.attached_types.remove_all();
        self.attached_type_chips.borrow_mut().clear();
        for kind in &filtered {
            let entry = self.type_chip(&self.attached_types, kind);
            self.attached_type_chips.borrow_mut().push(entry);
        }
        if *self.attached_type_keys.borrow() != filtered {
            *self.attached_type_keys.borrow_mut() = filtered;
            self.types.invalidate();
        }
        self.rebuild_type_chips();
        self.type_ctrl.retain_visible();
    }

    pub fn show_inspector(
        &self,
        targets: usize,
        tags: Vec<(TypedTag, usize)>,
        epoch: u64,
    ) {
        self.finder.sync(self.tab());
        self.show_create_buttons(&tags, targets, epoch);
        self.sync_attached_tags(targets, &tags);
        self.sync_attached_types(targets, &tags);
        self.epoch.set(epoch);
        self.show_lists();
    }

    pub fn show_stage(&self, shelf: &StageShelf, trash_mode: bool) {
        self.stage_pane.show(shelf, trash_mode);
    }

    #[cfg(test)]
    pub(crate) fn show_types_tab(&self) {
        self.tabs.set_visible_child_name(TYPES);
        self.finder.sync(SideTab::Types);
        self.show_lists();
    }

    #[cfg(test)]
    pub(crate) fn simulate_tag_click(&self, tag: &TypedTag, ctrl: bool) {
        self.tag_ctrl.handle_chip_click(tag.clone(), ctrl);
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
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;
    use ttfm::types::ItemId;

    use super::{
        attached_types_from_tags, can_attach_wanted, dragged_stage_height,
        is_interactive_target, resolve_drag_origin, selected_tags_heading,
        selected_types_heading, should_clear_stage_hover_mute,
        stage_expanded_height, widget_rect, Side, SideTab, TYPES,
    };
    use crate::app::{Msg, StageShelf, Staged};
    use crate::model::db::Db;
    use crate::model::query::{analyze_query_chips, STAR_QUERY};
    use crate::model::tags::parse_tag;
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
        assert!(!side.selected_type_box.is_visible());

        let tags = vec![(parse_tag("project:selector").unwrap(), 1)];
        side.show_inspector(1, tags.clone(), 1);
        assert_eq!(side.tab(), SideTab::Tags);
        assert!(side.selected_tag_box.is_visible());
        assert!(side.selected_type_box.is_visible());

        side.tabs.set_visible_child_name(TYPES);
        side.show_inspector(1, tags, 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert!(side.selected_tag_box.is_visible());
        assert!(side.selected_type_box.is_visible());

        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert!(!side.selected_tag_box.is_visible());
        assert!(!side.selected_type_box.is_visible());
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
    fn attached_types_from_tags_deduplicates_and_filters() {
        let tags = vec![
            (parse_tag("project:a").unwrap(), 1),
            (parse_tag("status:todo").unwrap(), 1),
            (parse_tag("project:b").unwrap(), 1),
            (parse_tag("null:ignored").unwrap(), 1),
        ];
        assert_eq!(
            attached_types_from_tags(&tags, ""),
            vec![TagType::from("project"), TagType::from("status")]
        );
        assert_eq!(
            attached_types_from_tags(&tags, "stat"),
            vec![TagType::from("status")]
        );
        assert!(attached_types_from_tags(&[], "").is_empty());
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
            selected_tags_heading(1, 5),
            "対象: 1 件・5 タグ (灰色は編集不可)"
        );
        assert_eq!(
            selected_tags_heading(3, 0),
            "対象: 3 件・0 タグ (灰色は編集不可)"
        );
        assert_eq!(selected_types_heading(2, 4), "対象: 2 件・4 Type");
    }

    #[test]
    fn side_expanders_default_expanded_and_reset_on_focus_exit() {
        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx);
            assert!(side.selected_tag_section.is_expanded());
            assert!(side.selected_type_section.is_expanded());
            assert!(side.system_section.is_expanded());
            assert_eq!(
                side.selected_tag_section.widget_name(),
                "selected-tags-expander"
            );
            assert_eq!(
                side.selected_type_section.widget_name(),
                "selected-types-expander"
            );
            assert_eq!(
                side.system_section.widget_name(),
                "system-tags-expander"
            );

            side.set_focused(true);
            side.selected_tag_section.set_expanded(false);
            side.selected_type_section.set_expanded(false);
            assert!(!side.selected_tag_section.is_expanded());
            assert!(!side.selected_type_section.is_expanded());

            side.set_focused(false);
            assert!(side.selected_tag_section.is_expanded());
            assert!(side.selected_type_section.is_expanded());
        });
    }
}
