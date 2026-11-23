use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::adder::{Adder, Mode};
use super::block::block;
use super::dnd::{self, Zone};
use super::overlay::Panel;
use super::window::{
    keep_window_handle_off_bar, pack_window_buttons, WINDOW_DRAG_MARGIN,
};
use super::{
    button, clear, focused_within, icon_button, on_click, scrolled, set_class,
    Ctx, Tx,
};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::query::{invalid_blocks, QueryBar, STAR_QUERY};

pub struct Bar {
    pub header: gtk::HeaderBar,
    ctx: Ctx,
    frame: gtk::Box,
    blocks: gtk::Box,
    blank: Blank,
    blocks_page: gtk::ScrolledWindow,
    raw: gtk::Entry,
    mode: gtk::Button,
    wrap: gtk::Button,
    error: gtk::Button,
    view: gtk::Button,
    tokens: RefCell<Vec<String>>,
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

fn raw_entry(
    tx: &Tx,
    syncing: &Rc<Cell<bool>>,
    pending: &Rc<RefCell<VecDeque<String>>>,
) -> gtk::Entry {
    let raw = gtk::Entry::new();
    raw.set_has_frame(false);
    raw.set_hexpand(true);
    raw.set_placeholder_text(Some(STAR_QUERY));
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
        let blocks_page = scrolled(&row, true);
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

        let view = gtk::Button::new();
        view.set_tooltip_text(Some("一覧表示切替"));
        on_click(&view, tx, Msg::ToggleView);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions.set_valign(gtk::Align::Center);
        actions.append(&view);
        actions.append(&settings_button(ctx));

        let title = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        title.set_hexpand(true);
        title.append(&mode);
        title.append(&frame);
        title.append(&actions);
        header.set_title_widget(Some(&title));

        Self {
            header,
            ctx: ctx.clone(),
            frame,
            blocks,
            blank,
            blocks_page,
            raw,
            mode,
            wrap,
            error,
            view,
            tokens: RefCell::default(),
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
        if *self.tokens.borrow() != tokens {
            self.ctx.panel.close_inside(&self.frame);
            clear(&self.blocks);
            for (index, token) in tokens.iter().enumerate() {
                self.blocks.append(&block(&self.ctx, index, token));
            }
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
    }

    pub fn show(&self, query: &QueryBar, list_view: bool) {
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
        self.view.set_icon_name(if list_view {
            "view-grid-symbolic"
        } else {
            "view-list-symbolic"
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use super::{mode_icon, Bar};
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::query::{QueryBar, STAR_QUERY};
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
        bar.show(&QueryBar::new("a:1"), false);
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
        bar.show(&query, false);
        assert_eq!(bar.raw.text(), "project:sel");

        let window = gtk::Window::new();
        window.set_child(Some(&bar.header));
        bar.raw.set_visible(true);
        bar.raw.set_can_focus(true);
        window.present();
        bar.raw.grab_focus();
        bar.raw.set_text("status:todo");
        query.set_draft("status:todo");
        bar.show(&query, false);
        assert_eq!(bar.raw.text(), "status:todo");

        assert!(query.submit("extension:rs").unwrap());
        bar.show(&query, false);
        assert_eq!(bar.raw.text(), "extension:rs");
        window.close();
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
        bar.show(&query, false);
        assert!(bar.mode.label().is_none());
        assert_eq!(
            bar.mode.icon_name().as_deref(),
            Some("input-keyboard-symbolic")
        );

        query.raw_mode = true;
        bar.show(&query, false);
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
        bar.show(&query, false);

        let window = gtk::Window::new();
        window.set_child(Some(&bar.header));
        bar.raw.set_visible(true);
        bar.raw.set_can_focus(true);
        window.present();
        let main = glib::MainContext::default();
        for _ in 0..10 {
            while main.iteration(false) {}
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        bar.raw.grab_focus();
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
                bar.show(&query, false);
            }
        }
        assert_eq!(bar.raw.text(), "aXd");
        assert_eq!(bar.raw.position(), 2);
        window.close();
    }

    #[test]
    fn raw_entry_keeps_cursor_across_multi_changed() {
        crate::on_gtk_thread(run_raw_keeps_cursor_across_multi_changed);
    }

    fn run_blocks_change_keeps_outside_panel_open() {
        let db = Rc::new(Db::with_samples().unwrap());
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

        let window = gtk::Window::new();
        window.set_child(Some(&overlay));
        window.present();

        ctx.panel
            .open(&outside, 0.0, 0.0, &gtk::Label::new(Some("Menu")));
        assert!(ctx.panel.is_open());
        bar.show(&QueryBar::new(STAR_QUERY), false);
        assert!(ctx.panel.is_open());
        window.close();
    }

    #[test]
    fn blocks_change_keeps_panel_anchored_outside_frame_open() {
        crate::on_gtk_thread(run_blocks_change_keeps_outside_panel_open);
    }
}
