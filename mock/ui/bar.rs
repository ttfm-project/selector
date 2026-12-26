use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::adder::{Adder, Mode};
use super::block::{block, BlockView};
use super::dnd::{self, Zone};
use super::overlay::Panel;
use super::window::{
    keep_window_handle_off_bar, pack_window_buttons, WINDOW_DRAG_MARGIN,
};
use super::{
    button, clear, focused_within, icon_button, scrolled, set_class, Ctx, Tx,
};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::identicon::{plan_label_compaction, CompactSlot};
use crate::model::query::{
    invalid_blocks, normalize_pasted_query, QueryBar, STAR_QUERY,
};

pub struct Bar {
    pub header: gtk::HeaderBar,
    pub controls: gtk::Box,
    ctx: Ctx,
    frame: gtk::Box,
    blocks: gtk::Box,
    blank: Blank,
    blocks_page: gtk::ScrolledWindow,
    raw: gtk::Entry,
    mode: gtk::Button,
    wrap: gtk::Button,
    error: gtk::Button,
    tokens: RefCell<Vec<String>>,
    block_views: Rc<RefCell<Vec<BlockView>>>,
    last_blocks_budget: Rc<Cell<i32>>,
    syncing: Rc<Cell<bool>>,
    pending_drafts: Rc<RefCell<VecDeque<String>>>,
    shown_draft: RefCell<String>,
}

#[derive(Clone)]
struct Blank {
    label: gtk::Label,
    adder: Adder,
    panel: Panel,
    blank: Rc<Cell<bool>>,
    editing: Rc<Cell<bool>>,
}

impl Blank {
    fn sync(&self) {
        let blank = self.blank.get();
        let busy = self.panel.is_open() || !self.adder.is_empty();
        let editing = self.editing.get() && blank && busy;
        self.editing.set(editing);
        self.label.set_visible(blank && !editing);
        self.adder.root.set_visible(!blank || editing);
        self.adder.set_joinable(!blank);
    }

    fn begin(&self) {
        if !self.blank.get() || self.editing.get() || !self.label.is_mapped() {
            return;
        }
        self.editing.set(true);
        self.label.set_visible(false);
        self.adder.root.set_visible(true);
        let adder = self.adder.clone();
        glib::idle_add_local_once(move || adder.offer_types());
    }
}

const ADD: Mode = Mode {
    tip: "条件を追加 (Type / 値をクリック)",
    join: "&",
    done: |join, operand| Msg::AppendQuery(join.to_string(), operand),
    candidates: Db::operand_candidates,
    compares: true,
};

fn mode_icon(raw: bool) -> &'static str {
    if raw {
        "view-app-grid-symbolic"
    } else {
        "input-keyboard-symbolic"
    }
}

fn settings_button(ctx: &Ctx) -> gtk::Button {
    let menu = gtk::Button::from_icon_name("emblem-system-symbolic");
    menu.set_tooltip_text(Some("メニュー・設定"));
    let ctx = ctx.clone();
    menu.connect_clicked(move |menu| {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let entries = [
            ("設定 (Preferences)", Msg::OpenSettings),
            ("初回セットアップ", Msg::OpenFirstRun),
        ];
        for (label, msg) in entries {
            content.append(&ctx.panel.button(label, &ctx.tx, msg));
        }
        ctx.panel.toggle(menu, &content);
    });
    menu
}

fn submit_raw(tx: &Tx, raw: &gtk::Entry) {
    tx.emit(Msg::SetQuery(raw.text().to_string()));
}

fn draft_raw(
    tx: &Tx,
    syncing: &Cell<bool>,
    pending: &RefCell<VecDeque<String>>,
    raw: &gtk::Entry,
) {
    if syncing.get() {
        return;
    }
    let text = raw.text().to_string();
    pending.borrow_mut().push_back(text.clone());
    tx.emit(Msg::UpdateDraft(text));
}

fn insert_pasted_query(raw: &gtk::Entry, pasted: &str) {
    let text = normalize_pasted_query(pasted);
    if let Some((start, end)) = raw.selection_bounds() {
        raw.delete_text(start, end);
    }
    let mut pos = raw.position();
    raw.insert_text(&text, &mut pos);
    raw.set_position(pos);
}

fn wire_raw_paste(raw: &gtk::Entry) {
    let Some(delegate) = raw.delegate() else {
        return;
    };
    let entry_weak = raw.downgrade();
    delegate.connect_local("paste-clipboard", false, move |values| {
        let Some(entry) = entry_weak.upgrade() else {
            return None;
        };
        if let Ok(obj) = values[0].get::<glib::Object>() {
            obj.stop_signal_emission_by_name("paste-clipboard");
        }
        let clipboard = WidgetExt::display(&entry).clipboard();
        let entry_async = entry.clone();
        clipboard.read_text_async(None::<&gtk::gio::Cancellable>, move |res| {
            // Non-text or empty clipboard payloads are intentionally ignored.
            if let Ok(Some(text)) = res {
                insert_pasted_query(&entry_async, &text);
            }
        });
        None
    });
}

fn raw_entry(
    tx: &Tx,
    syncing: &Rc<Cell<bool>>,
    pending: &Rc<RefCell<VecDeque<String>>>,
) -> gtk::Entry {
    let raw = gtk::Entry::new();
    raw.set_has_frame(false);
    raw.set_hexpand(true);
    raw.set_placeholder_text(Some(STAR_QUERY));
    wire_raw_paste(&raw);
    let submit = tx.clone();
    raw.connect_activate(move |raw| submit_raw(&submit, raw));
    let (typed, quiet, queued) = (tx.clone(), syncing.clone(), pending.clone());
    raw.connect_changed(move |raw| draft_raw(&typed, &quiet, &queued, raw));
    let focus = gtk::EventControllerFocus::new();
    let left = tx.clone();
    focus.connect_leave(move |_| left.emit(Msg::CommitDraft));
    raw.add_controller(focus);
    raw
}

fn external_draft_change(
    shown_draft: &RefCell<String>,
    pending: &RefCell<VecDeque<String>>,
    next: &str,
) -> bool {
    let unchanged = *shown_draft.borrow() == next;
    shown_draft.replace(next.to_string());
    if unchanged {
        return false;
    }
    let mut queue = pending.borrow_mut();
    if queue.front().is_some_and(|draft| draft == next) {
        queue.pop_front();
        return false;
    }
    queue.clear();
    true
}

fn sync_block_compaction(
    blocks_page: &gtk::ScrolledWindow,
    adder_root: &gtk::Box,
    views: &[BlockView],
    last_budget: &Cell<i32>,
    force: bool,
) {
    let avail = blocks_page.width();
    if avail <= 0 {
        return;
    }
    let adder_w = if adder_root.is_visible() {
        adder_root.measure(gtk::Orientation::Horizontal, -1).1 + 4
    } else {
        0
    };
    let budget = (avail - adder_w).max(1);
    if !force && budget == last_budget.get() {
        return;
    }
    last_budget.set(budget);
    let slots: Vec<CompactSlot> = views.iter().map(BlockView::slot).collect();
    for (view, compact) in
        views.iter().zip(plan_label_compaction(&slots, 4, budget))
    {
        view.set_compacted(compact);
    }
}

fn for_resize(
    hadj: &gtk::Adjustment,
    blocks_page: &gtk::ScrolledWindow,
    adder: &gtk::Box,
    views: &Rc<RefCell<Vec<BlockView>>>,
    budget: &Rc<Cell<i32>>,
) {
    let (p1, a1, v1, b1) = (
        blocks_page.clone(),
        adder.clone(),
        views.clone(),
        budget.clone(),
    );
    hadj.connect_changed(move |_| {
        sync_block_compaction(&p1, &a1, &v1.borrow(), &b1, false);
    });
    let (p2, a2, v2, b2) = (
        blocks_page.clone(),
        adder.clone(),
        views.clone(),
        budget.clone(),
    );
    hadj.connect_notify_local(Some("page-size"), move |_, _| {
        sync_block_compaction(&p2, &a2, &v2.borrow(), &b2, false);
    });
}

fn dismiss_panel_on_press(header: &gtk::HeaderBar, ctx: &Ctx) {
    let press = gtk::GestureClick::new();
    press.set_button(0);
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let panel = ctx.panel.clone();
    press.connect_pressed(move |_, _, _, _| panel.dismiss());
    header.add_controller(press);
}

impl Bar {
    pub fn new(ctx: &Ctx) -> Self {
        let tx = &ctx.tx;
        let header = gtk::HeaderBar::new();
        header.set_decoration_layout(Some(":close"));
        dismiss_panel_on_press(&header, ctx);
        pack_window_buttons(&header);

        let frame = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        frame.set_size_request(600, 38);
        frame.set_hexpand(true);
        frame.set_margin_end(WINDOW_DRAG_MARGIN);
        frame.add_css_class("ttql-input-box");
        keep_window_handle_off_bar(&header, &frame);
        dnd::drop_target(&frame, tx, || Zone::Query);

        let mode = icon_button(
            mode_icon(false),
            "ブロック表示 / テキスト入力 切替",
            tx,
            Msg::ToggleRawMode,
        );
        mode.set_valign(gtk::Align::Center);
        mode.set_margin_end(6);

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_valign(gtk::Align::Center);
        let blocks = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let blank = gtk::Label::new(Some(STAR_QUERY));
        blank.add_css_class("query-blank");
        blank.set_tooltip_text(Some("条件なし (クリックして条件を追加)"));
        row.append(&blank);
        row.append(&blocks);
        let adder = Adder::new(ctx, ADD);
        row.append(&adder.root);
        let blank = Blank {
            label: blank,
            adder,
            panel: ctx.panel.clone(),
            blank: Rc::default(),
            editing: Rc::default(),
        };
        let state = blank.clone();
        ctx.panel.on_close(move || state.sync());
        let click = gtk::GestureClick::new();
        let state = blank.clone();
        click.connect_released(move |_, _, _, _| state.begin());
        frame.add_controller(click);
        let adder_ref = blank.adder.root.clone();
        let block_views: Rc<RefCell<Vec<BlockView>>> = Rc::default();
        let last_blocks_budget = Rc::new(Cell::new(0));
        let blocks_page = scrolled(&row, true);
        let hadj = blocks_page.hadjustment();
        for_resize(
            &hadj,
            &blocks_page,
            &adder_ref,
            &block_views,
            &last_blocks_budget,
        );
        frame.append(&blocks_page);

        let syncing = Rc::new(Cell::new(false));
        let pending_drafts = Rc::new(RefCell::new(VecDeque::new()));
        let raw = raw_entry(tx, &syncing, &pending_drafts);
        frame.append(&raw);

        let wrap = button("( )", tx, Msg::WrapBlocks);
        wrap.add_css_class("paren-chip");
        wrap.set_tooltip_text(Some("選択した連続ブロックを括弧で囲む"));
        frame.append(&wrap);

        let error = gtk::Button::from_icon_name("dialog-warning-symbolic");
        let panel = ctx.panel.clone();
        error.connect_clicked(move |error| {
            let text = error.tooltip_text().unwrap_or_default();
            panel.toggle(error, &gtk::Label::new(Some(&text)));
        });
        frame.append(&error);

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions.set_valign(gtk::Align::Center);
        actions.append(&settings_button(ctx));

        let title = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        title.set_hexpand(true);
        title.append(&mode);
        title.append(&frame);
        title.append(&actions);
        header.set_title_widget(Some(&title));

        Self {
            header,
            controls: title,
            ctx: ctx.clone(),
            frame,
            blocks,
            blank,
            blocks_page,
            raw,
            mode,
            wrap,
            error,
            tokens: RefCell::default(),
            block_views,
            last_blocks_budget,
            syncing,
            pending_drafts,
            shown_draft: RefCell::default(),
        }
    }

    fn show_blocks(&self, query: &QueryBar) {
        let blank = query.is_blank();
        self.blank.blank.set(blank);
        self.blank.sync();
        self.blocks.set_visible(!blank);
        let tokens = query.blocks();
        let rebuilt = *self.tokens.borrow() != tokens;
        if rebuilt {
            self.ctx.panel.close_inside(&self.frame);
            clear(&self.blocks);
            let mut views = Vec::with_capacity(tokens.len());
            for (index, token) in tokens.iter().enumerate() {
                let view = block(&self.ctx, index, token);
                self.blocks.append(&view.root);
                views.push(view);
            }
            self.block_views.replace(views);
        }
        let invalid = match query.error {
            Some(_) => invalid_blocks(&tokens),
            None => Vec::new(),
        };
        let selected = query.selected_blocks();
        let mut child = self.blocks.first_child();
        for index in 0..tokens.len() {
            let Some(block) = child else {
                break;
            };
            let is_selected = selected
                .is_some_and(|(start, end)| (start..=end).contains(&index));
            set_class(&block, "block-selected", is_selected);
            set_class(&block, "tag-chip-error", invalid.contains(&index));
            child = block.next_sibling();
        }
        self.tokens.replace(tokens);
        if rebuilt {
            let views = self.block_views.borrow();
            sync_block_compaction(
                &self.blocks_page,
                &self.blank.adder.root,
                &views,
                &self.last_blocks_budget,
                true,
            );
            let (page, adder, views_ref, budget_ref) = (
                self.blocks_page.clone(),
                self.blank.adder.root.clone(),
                self.block_views.clone(),
                self.last_blocks_budget.clone(),
            );
            glib::idle_add_local_once(move || {
                sync_block_compaction(
                    &page,
                    &adder,
                    &views_ref.borrow(),
                    &budget_ref,
                    true,
                );
            });
        }
    }

    pub fn drop_join_operator(&self) -> &'static str {
        if !self.blocks_page.is_visible() || self.blank.blank.get() {
            return "&";
        }
        self.blank.adder.selected_join()
    }

    pub fn reset_join_operator(&self) {
        self.blank.adder.reset_join();
    }

    pub fn set_locked(&self, locked: bool) {
        if locked {
            if focused_within(&self.frame) {
                if let Some(window) =
                    self.frame.root().and_downcast::<gtk::Window>()
                {
                    GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
                }
            }
            self.ctx.panel.close_inside(&self.frame);
        }
        self.frame.set_sensitive(!locked);
        self.mode.set_sensitive(!locked);
    }

    pub fn show(&self, query: &QueryBar) {
        self.show_blocks(query);
        let focused = focused_within(&self.raw);
        let raw = query.shows_raw() || focused;
        self.blocks_page.set_visible(!raw);
        self.raw.set_visible(raw);
        self.wrap.set_visible(!raw);
        self.wrap.set_sensitive(query.wrapped().is_some());
        self.mode.set_icon_name(mode_icon(raw));
        let draft = match query.draft.trim() {
            STAR_QUERY => "",
            text => text,
        };
        let external = external_draft_change(
            &self.shown_draft,
            &self.pending_drafts,
            &query.draft,
        );
        self.syncing.set(true);
        if (!focused || external) && self.raw.text() != draft {
            self.raw.set_text(draft);
        }
        self.syncing.set(false);
        self.error.set_visible(query.error.is_some());
        self.error.set_tooltip_text(query.error.as_deref());
        set_class(&self.frame, "ttql-bar-error", query.error.is_some());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use super::{insert_pasted_query, mode_icon, Bar};
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::query::{QueryBar, STAR_QUERY};
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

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

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = vec![root.clone()];
        let mut index = 0;
        while index < found.len() {
            let mut child = found[index].first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                found.push(widget);
            }
            index += 1;
        }
        found
    }

    async fn collect(rx: relm4::Receiver<Msg>, seen: Rc<RefCell<Vec<Msg>>>) {
        while let Some(msg) = rx.recv().await {
            seen.borrow_mut().push(msg);
        }
    }

    fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    fn run_new_omits_star_handle_and_step_buttons() {
        let ctx = test_ctx();
        let bar = Bar::new(&ctx);
        let widgets = descendants(bar.header.upcast_ref());
        let icons: Vec<String> = widgets
            .iter()
            .filter_map(|widget| widget.downcast_ref::<gtk::Button>())
            .filter_map(|button| button.icon_name())
            .map(String::from)
            .collect();
        assert!(icons.contains(&"emblem-system-symbolic".to_string()));
        let removed = [
            "starred-symbolic",
            "go-previous-symbolic",
            "go-next-symbolic",
            "view-grid-symbolic",
            "view-list-symbolic",
        ];
        for icon in removed {
            assert!(!icons.contains(&icon.to_string()), "{icon}");
        }
        let handle = widgets
            .iter()
            .filter_map(|widget| widget.downcast_ref::<gtk::Label>())
            .any(|label| label.label() == "⠿");
        assert!(!handle);
    }

    #[test]
    fn new_omits_star_handle_and_step_buttons() {
        crate::on_gtk_thread(run_new_omits_star_handle_and_step_buttons);
    }

    fn leave_focus(entry: &gtk::Entry) {
        let controllers = entry.observe_controllers();
        let focus = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .find_map(|item| item.downcast::<gtk::EventControllerFocus>().ok())
            .expect("the raw entry must watch its focus");
        focus.emit_by_name::<()>("leave", &[]);
    }

    fn run_raw_entry_tracks_draft_and_commits_on_leave() {
        let (ctx, rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
        let bar = Bar::new(&ctx);
        bar.show(&QueryBar::new("a:1"));
        assert_eq!(bar.raw.text(), "a:1");
        assert!(drain(&seen).is_empty());

        bar.raw.set_text("a:1 & b");
        let sent = drain(&seen);
        let typed =
            |msg: &Msg| matches!(msg, Msg::UpdateDraft(t) if t == "a:1 & b");
        assert!(sent.iter().any(typed), "{sent:?}");

        leave_focus(&bar.raw);
        let sent = drain(&seen);
        assert!(sent.iter().any(|msg| matches!(msg, Msg::CommitDraft)));
    }

    #[test]
    fn raw_entry_tracks_draft_and_commits_on_focus_leave() {
        crate::on_gtk_thread(run_raw_entry_tracks_draft_and_commits_on_leave);
    }

    fn run_raw_entry_keeps_draft_and_syncs_external() {
        let ctx = test_ctx();
        let bar = Bar::new(&ctx);
        let mut query = QueryBar::new(STAR_QUERY);
        query.set_draft("project:sel");
        bar.show(&query);
        assert_eq!(bar.raw.text(), "project:sel");

        bar.raw.set_visible(true);
        bar.raw.set_can_focus(true);
        let _win = crate::test_window(600, 120, &bar.header);
        bar.raw.grab_focus();
        bar.raw.set_text("status:todo");
        query.set_draft("status:todo");
        bar.show(&query);
        assert_eq!(bar.raw.text(), "status:todo");

        assert!(query.submit("extension:rs").unwrap());
        bar.show(&query);
        assert_eq!(bar.raw.text(), "extension:rs");
    }

    #[test]
    fn raw_entry_keeps_draft_when_committed_is_star_and_syncs_external_changes()
    {
        crate::on_gtk_thread(run_raw_entry_keeps_draft_and_syncs_external);
    }

    #[test]
    fn mode_icon_uses_symbolic_names_for_both_modes() {
        assert_eq!(mode_icon(false), "input-keyboard-symbolic");
        assert_eq!(mode_icon(true), "view-app-grid-symbolic");
    }

    fn run_new_places_mode_left_of_frame() {
        let ctx = test_ctx();
        let bar = Bar::new(&ctx);
        assert_eq!(
            bar.mode.icon_name().as_deref(),
            Some("input-keyboard-symbolic")
        );
        assert_eq!(
            bar.mode.next_sibling().as_ref(),
            Some(bar.frame.upcast_ref())
        );
    }

    #[test]
    fn new_places_mode_icon_button_left_of_frame() {
        crate::on_gtk_thread(run_new_places_mode_left_of_frame);
    }

    fn run_show_updates_mode_icon() {
        let ctx = test_ctx();
        let bar = Bar::new(&ctx);
        let mut query = QueryBar::new(STAR_QUERY);
        bar.show(&query);
        assert!(bar.mode.label().is_none());
        assert_eq!(
            bar.mode.icon_name().as_deref(),
            Some("input-keyboard-symbolic")
        );

        query.raw_mode = true;
        bar.show(&query);
        assert!(bar.mode.label().is_none());
        assert_eq!(
            bar.mode.icon_name().as_deref(),
            Some("view-app-grid-symbolic")
        );
    }

    #[test]
    fn show_switches_mode_icon_without_text_label() {
        crate::on_gtk_thread(run_show_updates_mode_icon);
    }

    fn run_raw_keeps_cursor_across_multi_changed() {
        let (ctx, rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
        let bar = Bar::new(&ctx);
        let mut query = QueryBar::new("abcd");
        bar.show(&query);

        bar.raw.set_visible(true);
        bar.raw.set_can_focus(true);
        let _win = crate::test_window(600, 120, &bar.header);
        bar.raw.grab_focus();
        crate::pump_until(std::time::Duration::from_millis(100), || {
            crate::ui::focused_within(&bar.raw)
        });
        bar.raw.select_region(0, 0);
        bar.raw.set_position(1);
        assert!(crate::ui::focused_within(&bar.raw));

        bar.raw.delete_text(1, 3);
        let mut pos = 1;
        bar.raw.insert_text("X", &mut pos);
        bar.raw.set_position(pos);
        assert_eq!(bar.raw.text(), "aXd");
        assert_eq!(bar.raw.position(), 2);

        for msg in drain(&seen) {
            if let Msg::UpdateDraft(text) = msg {
                query.set_draft(&text);
                bar.show(&query);
            }
        }
        assert_eq!(bar.raw.text(), "aXd");
        assert_eq!(bar.raw.position(), 2);
    }

    #[test]
    fn raw_entry_keeps_cursor_across_multi_changed() {
        crate::on_gtk_thread(run_raw_keeps_cursor_across_multi_changed);
    }

    fn run_blocks_change_keeps_outside_panel_open() {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&ctx);
        let outside = gtk::Button::with_label("Row");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar.header);
        root.append(&outside);
        overlay.set_child(Some(&root));

        let _win = crate::test_window(600, 120, &overlay);

        ctx.panel
            .open(&outside, 0.0, 0.0, &gtk::Label::new(Some("Menu")));
        assert!(ctx.panel.is_open());
        bar.show(&QueryBar::new(STAR_QUERY));
        assert!(ctx.panel.is_open());
    }

    #[test]
    fn blocks_change_keeps_panel_anchored_outside_frame_open() {
        crate::on_gtk_thread(run_blocks_change_keeps_outside_panel_open);
    }

    fn run_set_locked_clears_focus_and_closes_bar_panel() {
        let ctx = test_ctx_with_rx().0;
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx: ctx.tx,
            db: ctx.db,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&ctx);
        let outside = gtk::Button::with_label("Row");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar.header);
        root.append(&outside);
        overlay.set_child(Some(&root));
        let _win = crate::test_window(600, 120, &overlay);

        let mut query = QueryBar::new(STAR_QUERY);
        query.raw_mode = true;
        bar.show(&query);
        bar.raw.grab_focus();
        crate::pump_until(std::time::Duration::from_millis(100), || {
            crate::ui::focused_within(&bar.frame)
        });
        assert!(crate::ui::focused_within(&bar.frame));

        ctx.panel
            .open(&bar.frame, 10.0, 10.0, &gtk::Label::new(Some("Cand")));
        assert!(ctx.panel.is_open());

        bar.set_locked(true);
        assert!(!bar.frame.is_sensitive());
        assert!(!bar.mode.is_sensitive());
        assert!(!crate::ui::focused_within(&bar.frame));
        assert!(!ctx.panel.is_open());

        ctx.panel
            .open(&outside, 0.0, 0.0, &gtk::Label::new(Some("Outside")));
        bar.set_locked(true);
        assert!(ctx.panel.is_open());

        bar.set_locked(false);
        assert!(bar.frame.is_sensitive());
        assert!(bar.mode.is_sensitive());
    }

    #[test]
    fn set_locked_disables_frame_and_mode_clears_focus_and_closes_bar_panel() {
        crate::on_gtk_thread(run_set_locked_clears_focus_and_closes_bar_panel);
    }

    #[test]
    fn insert_pasted_query_replaces_selection_and_joins_multiline_tags() {
        crate::on_gtk_thread(|| {
            let entry = gtk::Entry::new();
            entry.set_text("prefix_OLD_suffix");
            entry.select_region(7, 10);
            insert_pasted_query(&entry, "item_id:File(0)\nitem_id:File(1)");
            assert_eq!(
                entry.text(),
                "prefix_item_id:File(0) | item_id:File(1)_suffix"
            );
        });
    }

    #[test]
    fn drop_join_operator_tracks_adder_and_resets_to_and() {
        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let bar = Bar::new(&ctx);
            overlay.set_child(Some(&bar.header));
            let _win = crate::test_window(700, 120, &overlay);

            let mut query = QueryBar::new("a:1");
            bar.show(&query);
            assert_eq!(bar.drop_join_operator(), "&");

            let join_btn = descendants(bar.header.upcast_ref())
                .into_iter()
                .find(|w| w.widget_name() == "query-adder-join")
                .and_downcast::<gtk::Button>()
                .expect("query-adder-join must exist");
            join_btn.emit_clicked();
            let choice = descendants(overlay.upcast_ref())
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Button>().ok())
                .find(|b| b.label().as_deref() == Some("-"))
                .expect("- join option must exist");
            choice.emit_clicked();
            assert_eq!(bar.drop_join_operator(), "-");

            query.raw_mode = true;
            bar.show(&query);
            assert_eq!(bar.drop_join_operator(), "&");

            query.raw_mode = false;
            bar.show(&query);
            assert_eq!(bar.drop_join_operator(), "-");

            bar.show(&QueryBar::new(STAR_QUERY));
            assert_eq!(bar.drop_join_operator(), "&");

            bar.show(&query);
            bar.reset_join_operator();
            assert_eq!(bar.drop_join_operator(), "&");
            assert_eq!(join_btn.label().as_deref(), Some("&"));
        });
    }
}
