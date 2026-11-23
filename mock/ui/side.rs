use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::edit::EditStrategy;
use ttfm::{TagType, TypedTag};

use super::dnd::{self, Origin, Payload, Zone};
use super::{
    button, chip, clear, delete_menu, on_click, scrolled, set_class, Ctx, Tx,
};
use crate::app::{Msg, Staged};
use crate::model::db::{TagCursor, TagFilter};
use crate::model::tags::{
    can_untag, definable_tag, definable_type, is_editable, strategy_of,
    tag_text,
};

const SELECTED: &str = "selected";
const TAGS: &str = "tags";
const TYPES: &str = "types";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Selected,
    Tags,
    Types,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagList {
    User,
    System,
    Types,
    Bottom,
    SystemOpened,
}

struct Listing {
    flow: gtk::FlowBox,
    more: gtk::Button,
    next: Cell<Option<TagCursor>>,
    started: Cell<bool>,
    loaded_for: RefCell<Option<(u64, TagFilter)>>,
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
        }
    }

    fn reset(&self) {
        self.flow.remove_all();
        self.more.set_visible(false);
        self.next.set(None);
        self.started.set(false);
    }

    fn is_stale(&self, key: &(u64, TagFilter)) -> bool {
        self.loaded_for.borrow().as_ref() != Some(key)
    }

    fn renew(&self, key: (u64, TagFilter)) {
        self.reset();
        self.loaded_for.replace(Some(key));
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

pub struct Side {
    pub inspector: gtk::Box,
    pub stage: gtk::Box,
    ctx: Ctx,
    tabs: gtk::Stack,
    tab_notify: glib::SignalHandlerId,
    selected_tab: gtk::Widget,
    heading: gtk::Label,
    attached: gtk::FlowBox,
    finder: Finder,
    create: gtk::Button,
    tags: Listing,
    system: Listing,
    system_section: gtk::Expander,
    types: Listing,
    chips: gtk::Box,
    trash: gtk::Button,
    shown_attached: RefCell<(usize, Vec<(TypedTag, usize)>)>,
    epoch: Cell<u64>,
    shown_create: RefCell<(SideTab, String, u64, usize)>,
    shown_staged: RefCell<Vec<Staged>>,
}

impl Side {
    pub fn new(ctx: &Ctx) -> Self {
        let tx = &ctx.tx;
        let heading = gtk::Label::new(None);
        let attached = chip_flow();
        let tags = Listing::new(ctx, TagList::User);
        let system = Listing::new(ctx, TagList::System);
        let types = Listing::new(ctx, TagList::Types);
        let system_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        system_box.append(&system.flow);
        system_box.append(&system.more);
        let system_section = gtk::Expander::new(Some("システム"));
        system_section.set_child(Some(&system_box));
        let opened = tx.clone();
        system_section.connect_expanded_notify(move |section| {
            if section.is_expanded() {
                opened.emit(Msg::MoreTags(TagList::SystemOpened));
            }
        });
        let finder = Finder::new(tx);
        let create = gtk::Button::new();
        create.add_css_class("tag-chip");
        create.set_halign(gtk::Align::Start);
        create.set_visible(false);
        let adding = tx.clone();
        create.connect_clicked(move |create| {
            let text = create.widget_name().to_string();
            adding.emit(Msg::SideAdd(text));
        });
        let tabs = gtk::Stack::new();
        let selected = page(&[heading.upcast_ref(), attached.upcast_ref()]);
        tabs.add_titled(&selected, Some(SELECTED), "選択中");
        let all = page(&[
            tags.flow.upcast_ref(),
            tags.more.upcast_ref(),
            system_section.upcast_ref(),
        ]);
        load_at_bottom(&all, ctx, TagList::Bottom);
        tabs.add_titled(&all, Some(TAGS), "全タグ");
        let kinds = page(&[types.flow.upcast_ref(), types.more.upcast_ref()]);
        load_at_bottom(&kinds, ctx, TagList::Types);
        tabs.add_titled(&kinds, Some(TYPES), "Type");
        tabs.set_visible_child_name(TAGS);
        let switched = tx.clone();
        let tab_notify = tabs.connect_visible_child_name_notify(move |_| {
            switched.emit(Msg::Refresh);
        });
        let switcher = gtk::StackSwitcher::new();
        switcher.set_stack(Some(&tabs));
        let selected_tab = switcher
            .first_child()
            .expect("selected tab button must exist");
        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 6);
        inspector.set_size_request(280, -1);
        inspector.set_margin_start(6);
        finder.root.set_margin_top(6);
        inspector.append(&finder.root);
        inspector.append(&switcher);
        inspector.append(&create);
        inspector.append(&tabs);
        dnd::drop_target(&inspector, tx, || Zone::Side);

        let stage = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        stage.set_size_request(-1, 42);
        stage.set_margin_start(6);
        stage.append(&gtk::Label::new(Some("仮置き:")));
        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        chips.set_valign(gtk::Align::Center);
        stage.append(&scrolled(&chips, true));
        let trash = gtk::Button::from_icon_name("user-trash-symbolic");
        trash.set_tooltip_text(Some("ゴミ箱 (D&Dで削除 / クリックで選択削除)"));
        on_click(&trash, tx, Msg::ToggleTrash);
        dnd::drop_target(&trash, tx, || Zone::Trash);
        stage.append(&trash);
        dnd::drop_target(&stage, tx, || Zone::Stage);

        let side = Self {
            inspector,
            stage,
            ctx: ctx.clone(),
            tabs,
            tab_notify,
            selected_tab,
            heading,
            attached,
            finder,
            create,
            tags,
            system,
            system_section,
            types,
            chips,
            trash,
            shown_attached: RefCell::default(),
            epoch: Cell::new(0),
            shown_create: RefCell::new((
                SideTab::Tags,
                String::new(),
                u64::MAX,
                0,
            )),
            shown_staged: RefCell::default(),
        };
        side.set_selected_enabled(false);
        side
    }

    pub fn tab(&self) -> SideTab {
        match self.tabs.visible_child_name().as_deref() {
            Some(SELECTED) => SideTab::Selected,
            Some(TYPES) => SideTab::Types,
            _ => SideTab::Tags,
        }
    }

    pub fn clear_finder(&self) {
        self.finder.reset();
    }

    fn wanted(&self) -> String {
        let filter = self.finder.filter(self.tab());
        match self.tab() {
            SideTab::Types => filter.kind().to_string(),
            _ => format!("{}:{}", filter.kind(), filter.label()),
        }
    }

    fn is_missing(
        &self,
        attached: &[(TypedTag, usize)],
        targets: usize,
    ) -> bool {
        let text = self.wanted();
        match self.tab() {
            SideTab::Selected => definable_tag(&text).is_ok_and(|tag| {
                let on_all = |(held, count): &(TypedTag, usize)| {
                    *held == tag && *count == targets
                };
                targets > 0 && !attached.iter().any(on_all)
            }),
            SideTab::Tags => definable_tag(&text)
                .is_ok_and(|tag| !self.ctx.db.knows_tag(&tag)),
            SideTab::Types => definable_type(&text)
                .is_ok_and(|kind| !self.ctx.db.knows_type(&kind)),
        }
    }

    fn show_create(
        &self,
        attached: &[(TypedTag, usize)],
        targets: usize,
        epoch: u64,
    ) {
        let key = (self.tab(), self.wanted(), epoch, targets);
        if replaced(&self.shown_create, key) || self.tab() == SideTab::Selected
        {
            let missing = self.is_missing(attached, targets);
            self.create.set_visible(missing);
            let wanted = self.wanted();
            self.create.set_label(&format!("+ ({wanted})"));
            self.create.set_widget_name(&wanted);
            self.create.set_tooltip_text(Some(match self.tab() {
                SideTab::Selected => "選択アイテムへ付与",
                SideTab::Tags => "新しいタグを作成",
                SideTab::Types => "新しい Type を作成",
            }));
        }
    }

    fn set_selected_enabled(&self, enabled: bool) {
        self.selected_tab.set_sensitive(enabled);
    }

    fn select_tab(&self, name: &str) {
        self.tabs.block_signal(&self.tab_notify);
        self.tabs.set_visible_child_name(name);
        self.tabs.unblock_signal(&self.tab_notify);
    }

    pub fn show_selected_tab(&self) {
        self.set_selected_enabled(true);
        self.select_tab(SELECTED);
    }

    fn attached_chip(&self, tag: &TypedTag, count: usize, of: usize) {
        let tag_type = tag.tag_type();
        let editable = is_editable(&tag_type) && can_untag(&tag_type);
        let text = match count < of {
            true => format!("{tag} ({count}/{of})"),
            false => tag.to_string(),
        };
        let class = match editable {
            true => "tag-chip",
            false => "tag-chip-forbidden",
        };
        let attached = chip(&text, class);
        on_click(&attached, &self.ctx.tx, Msg::RemoveTag(tag.clone()));
        let zone = Zone::Chip(tag.clone());
        dnd::drop_target(&attached, &self.ctx.tx, move || zone.clone());
        if editable {
            let payload = Payload::Tag(tag.clone(), Origin::Inspector);
            dnd::chip_source(&attached, payload.clone(), &tag.to_string());
            delete_menu(&attached, &self.ctx, move || Some(payload.clone()));
        }
        self.attached.append(&attached);
    }

    fn library_chip(&self, flow: &gtk::FlowBox, tag: &TypedTag) {
        let tx = &self.ctx.tx;
        let known = chip(&tag.to_string(), "tag-chip");
        on_click(&known, tx, Msg::AppendQuery("&".into(), tag_text(tag)));
        let zone = Zone::Chip(tag.clone());
        dnd::drop_target(&known, tx, move || zone.clone());
        let payload = Payload::Tag(tag.clone(), Origin::Library);
        dnd::chip_source(&known, payload, &tag.to_string());
        flow.append(&known);
    }

    fn type_chip(&self, tag_type: &TagType) {
        let strategy = match strategy_of(tag_type) {
            Some(EditStrategy::Replace) => "set",
            Some(EditStrategy::Append) => "append",
            Some(_) => "auto",
            None => "固定",
        };
        let kind = chip(&format!("{tag_type} ({strategy})"), "tag-chip");
        let query = format!("{tag_type}:");
        on_click(
            &kind,
            &self.ctx.tx,
            Msg::AppendQuery("&".into(), query.clone()),
        );
        let payload = Payload::Type(tag_type.clone(), Origin::Library);
        dnd::chip_source(&kind, payload, &query);
        self.types.flow.append(&kind);
    }

    fn load_tags(&self, list: &Listing, system: bool) {
        let Some(from) = list.cursor() else {
            return;
        };
        let db = &self.ctx.db;
        let page = match system {
            true => {
                db.system_tag_page(&self.finder.filter(SideTab::Tags), from)
            }
            false => db.user_tag_page(&self.finder.filter(SideTab::Tags), from),
        };
        for tag in &page.entries {
            self.library_chip(&list.flow, tag);
        }
        list.loaded(page.next);
    }

    fn load_types(&self) {
        let Some(from) = self.types.cursor() else {
            return;
        };
        let filter = self.finder.filter(SideTab::Types);
        let page = self.ctx.db.type_page(filter.kind(), from);
        page.entries.iter().for_each(|kind| self.type_chip(kind));
        self.types.loaded(page.next);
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

    fn show_lists(&self) {
        match self.tab() {
            SideTab::Tags => {
                if self.fresh(&self.tags, SideTab::Tags) {
                    self.load_tags(&self.tags, false);
                }
                let open = self.system_section.is_expanded();
                if open && self.fresh(&self.system, SideTab::Tags) {
                    self.load_tags(&self.system, true);
                }
            }
            SideTab::Types => {
                if self.fresh(&self.types, SideTab::Types) {
                    self.load_types();
                }
            }
            SideTab::Selected => {}
        }
    }

    pub fn load_more(&self, list: TagList) {
        let system_open = self.system_section.is_expanded();
        match list {
            TagList::User => self.load_tags(&self.tags, false),
            TagList::System => self.load_tags(&self.system, true),
            TagList::Types => self.load_types(),
            TagList::Bottom if self.tags.cursor().is_some() => {
                self.load_tags(&self.tags, false);
            }
            TagList::Bottom if system_open => {
                self.load_tags(&self.system, true);
            }
            TagList::SystemOpened => self.show_lists(),
            TagList::Bottom => {}
        }
    }

    pub fn show_inspector(
        &self,
        targets: usize,
        tags: Vec<(TypedTag, usize)>,
        epoch: u64,
    ) {
        self.set_selected_enabled(targets > 0);
        if targets == 0 && self.tab() == SideTab::Selected {
            self.select_tab(TAGS);
        }
        self.finder.sync(self.tab());
        self.show_create(&tags, targets, epoch);
        let filter = self.finder.filter(SideTab::Tags);
        self.heading.set_text(&match targets {
            0 => "アイテムを選択すると\nタグが表示されます".to_string(),
            count => format!("対象: {count} 件 (灰色は編集不可)"),
        });
        let tags: Vec<(TypedTag, usize)> = tags
            .into_iter()
            .filter(|(tag, _)| filter.admits(tag))
            .collect();
        if replaced(&self.shown_attached, (targets, tags.clone())) {
            self.attached.remove_all();
            for (tag, count) in &tags {
                self.attached_chip(tag, *count, targets);
            }
        }
        self.epoch.set(epoch);
        self.show_lists();
    }

    pub fn show_stage(&self, staged: &[Staged], trash_mode: bool) {
        set_class(&self.trash, "trash-active", trash_mode);
        if !replaced(&self.shown_staged, staged.to_vec()) {
            return;
        }
        clear(&self.chips);
        for (index, entry) in staged.iter().enumerate() {
            let text = entry.text();
            let placed = chip(&text, "tag-chip");
            on_click(&placed, &self.ctx.tx, Msg::StagedClicked(index));
            let payload = entry.payload(index);
            dnd::chip_source(&placed, payload.clone(), &text);
            delete_menu(&placed, &self.ctx, move || Some(payload.clone()));
            self.chips.append(&placed);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use super::{Side, SideTab, SELECTED, TYPES};
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    fn test_ctx_with_rx() -> (Ctx, relm4::Receiver<Msg>) {
        let db = Rc::new(Db::with_samples().unwrap());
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

    fn run_set_selected_enabled() {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let tab = &side.selected_tab;
        assert!(!tab.is_sensitive());

        side.set_selected_enabled(true);
        assert!(tab.is_sensitive());

        side.set_selected_enabled(false);
        assert!(!tab.is_sensitive());
    }

    #[test]
    fn set_selected_enabled_toggles_initial_disabled_tab() {
        crate::on_gtk_thread(run_set_selected_enabled);
    }

    fn run_show_selected_tab() {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let tab = &side.selected_tab;
        assert!(!tab.is_sensitive());

        side.show_selected_tab();
        assert!(tab.is_sensitive());
        assert_eq!(side.tab(), SideTab::Selected);
    }

    #[test]
    fn show_selected_tab_enables_and_activates_selected_tab() {
        crate::on_gtk_thread(run_show_selected_tab);
    }

    fn run_show_inspector_sync() {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let tab = &side.selected_tab;

        side.show_inspector(1, Vec::new(), 1);
        assert!(tab.is_sensitive());
        assert_eq!(side.tab(), SideTab::Tags);

        side.show_selected_tab();
        side.show_inspector(0, Vec::new(), 1);
        assert!(!tab.is_sensitive());
        assert_eq!(side.tab(), SideTab::Tags);

        side.tabs.set_visible_child_name(TYPES);
        side.show_inspector(0, Vec::new(), 1);
        assert!(!tab.is_sensitive());
        assert_eq!(side.tab(), SideTab::Types);
    }

    #[test]
    fn show_inspector_syncs_selected_tab_availability() {
        crate::on_gtk_thread(run_show_inspector_sync);
    }

    async fn watch_refreshes(rx: relm4::Receiver<Msg>, count: Rc<Cell<usize>>) {
        while let Some(msg) = rx.recv().await {
            if matches!(msg, Msg::Refresh) {
                count.set(count.get() + 1);
            }
        }
    }

    fn drain_refreshes(refreshes: &Cell<usize>) -> usize {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        refreshes.replace(0)
    }

    fn run_select_tab_suppresses_refresh() {
        let (ctx, rx) = test_ctx_with_rx();
        let refreshes = Rc::new(Cell::new(0usize));
        glib::MainContext::default()
            .spawn_local(watch_refreshes(rx, refreshes.clone()));
        let side = Side::new(&ctx);
        assert_eq!(drain_refreshes(&refreshes), 0);

        side.select_tab(SELECTED);
        assert_eq!(side.tab(), SideTab::Selected);
        assert_eq!(drain_refreshes(&refreshes), 0);

        side.tabs.set_visible_child_name(TYPES);
        assert_eq!(side.tab(), SideTab::Types);
        assert_eq!(drain_refreshes(&refreshes), 1);
    }

    #[test]
    fn select_tab_switches_without_emitting_refresh() {
        crate::on_gtk_thread(run_select_tab_suppresses_refresh);
    }
}
