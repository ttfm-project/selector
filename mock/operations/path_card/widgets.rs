use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;
use ttfm::edit::confirm::TargetConflict;

use super::env::PathEnv;
use super::path_parts::{
    filter_dir_candidates, highlight_dir_markup, relative_dirs_for_drv,
    strip_line_breaks,
};
use super::{OpKind, PathConflictChoice};
use crate::kit::{clear, set_class, stack_icon_with_badge};
use crate::operations::decal_dialog::{build_direction_cards, DecalSide};

pub(super) struct MiniCard {
    pub(super) frame: gtk::Box,
    pub(super) icon: Option<gtk::Image>,
    pub(super) badge: Option<gtk::Label>,
    pub(super) title: gtk::Label,
    pub(super) sub: gtk::Label,
}

fn find_stack_badge(overlay: &gtk::Overlay) -> Option<gtk::Label> {
    let mut child = overlay.first_child();
    while let Some(w) = child {
        if w.widget_name() == "stack-count-badge" {
            return w.downcast::<gtk::Label>().ok();
        }
        child = w.next_sibling();
    }
    None
}

pub(super) fn build_mini_card(
    is_stack: bool,
    stack_count: usize,
    custom_icon: Option<gtk::Widget>,
) -> MiniCard {
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 6);
    frame.add_css_class("decal-mini-card");
    frame.set_size_request(200, -1);
    frame.set_halign(gtk::Align::Center);
    frame.set_valign(gtk::Align::Center);

    let sub = gtk::Label::new(None);
    sub.add_css_class("decal-mini-card-sub");
    sub.set_ellipsize(pango::EllipsizeMode::None);
    sub.set_wrap(true);
    sub.set_wrap_mode(pango::WrapMode::Char);
    sub.set_justify(gtk::Justification::Center);
    sub.set_max_width_chars(24);
    sub.set_halign(gtk::Align::Center);

    if is_stack {
        frame.add_css_class("decal-mini-card-stack");
        let icon = stack_icon_with_badge(32, stack_count);
        let badge = find_stack_badge(&icon);

        let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        title_row.set_halign(gtk::Align::Center);
        let first_lbl = gtk::Label::new(None);
        first_lbl.add_css_class("decal-mini-card-label");
        first_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
        first_lbl.set_max_width_chars(13);
        let dots_lbl = gtk::Label::new(Some("..."));
        dots_lbl.add_css_class("decal-mini-card-label");
        title_row.append(&first_lbl);
        title_row.append(&dots_lbl);

        frame.append(&icon);
        frame.append(&title_row);
        frame.append(&sub);
        return MiniCard {
            frame,
            icon: None,
            badge,
            title: first_lbl,
            sub,
        };
    }

    let (icon_widget, img_opt) = match custom_icon {
        Some(w) => {
            w.add_css_class("decal-mini-card-icon");
            w.set_halign(gtk::Align::Center);
            w.set_valign(gtk::Align::Center);
            let img = w.clone().downcast::<gtk::Image>().ok();
            (w, img)
        }
        None => {
            let img = gtk::Image::from_icon_name("text-x-generic-symbolic");
            img.add_css_class("decal-mini-card-icon");
            img.set_pixel_size(32);
            img.set_halign(gtk::Align::Center);
            (img.clone().upcast(), Some(img))
        }
    };

    let title = gtk::Label::new(None);
    title.add_css_class("decal-mini-card-label");
    title.set_ellipsize(pango::EllipsizeMode::Middle);
    title.set_max_width_chars(16);
    title.set_halign(gtk::Align::Center);

    frame.append(&icon_widget);
    frame.append(&title);
    frame.append(&sub);
    MiniCard {
        frame,
        icon: img_opt,
        badge: None,
        title,
        sub,
    }
}

pub(super) fn build_part_row(
    caption: &str,
    entry: &gtk::Entry,
    extra: Option<&impl IsA<gtk::Widget>>,
    caption_group: &gtk::SizeGroup,
    trailing_group: &gtk::SizeGroup,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let lbl = gtk::Label::new(Some(caption));
    lbl.add_css_class("path-part-caption");
    lbl.set_halign(gtk::Align::Start);
    lbl.set_xalign(0.0);
    caption_group.add_widget(&lbl);
    row.append(&lbl);
    row.append(entry);
    let trailing = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    trailing.set_hexpand(false);
    trailing.set_halign(gtk::Align::Start);
    if let Some(widget) = extra {
        trailing.append(widget);
    }
    trailing_group.add_widget(&trailing);
    row.append(&trailing);
    row
}

pub(super) fn make_part_entry(placeholder: Option<&str>) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.add_css_class("path-part-entry");
    entry.set_placeholder_text(placeholder);
    entry.set_hexpand(true);
    entry
}

pub(super) struct FloatingMenu {
    pub(super) backdrop: gtk::Box,
    pub(super) panel: gtk::Box,
    active_tag: Cell<Option<&'static str>>,
}

impl FloatingMenu {
    pub(super) fn new(overlay: &gtk::Overlay) -> Self {
        let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
        backdrop.set_halign(gtk::Align::Fill);
        backdrop.set_valign(gtk::Align::Fill);
        backdrop.set_hexpand(true);
        backdrop.set_vexpand(true);
        backdrop.set_visible(false);

        let panel = gtk::Box::new(gtk::Orientation::Vertical, 2);
        panel.add_css_class("path-floating-menu");
        panel.set_halign(gtk::Align::Start);
        panel.set_valign(gtk::Align::Start);
        panel.set_visible(false);

        let bd_w = backdrop.downgrade();
        let pn_w = panel.downgrade();
        overlay.add_overlay(&backdrop);
        overlay.add_overlay(&panel);
        let menu = Self {
            backdrop,
            panel,
            active_tag: Cell::new(None),
        };
        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            if let Some(bd) = bd_w.upgrade() {
                bd.set_visible(false);
            }
            if let Some(pn) = pn_w.upgrade() {
                pn.set_visible(false);
            }
        });
        menu.backdrop.add_controller(click);
        menu
    }

    pub(super) fn is_open_for(&self, tag: &'static str) -> bool {
        self.active_tag.get() == Some(tag) && self.panel.is_visible()
    }

    pub(super) fn close(&self) {
        self.active_tag.set(None);
        self.backdrop.set_visible(false);
        self.panel.set_visible(false);
    }

    pub(super) fn open_under(
        &self,
        tag: &'static str,
        anchor: &impl IsA<gtk::Widget>,
        wrap: &gtk::Overlay,
        align_right: bool,
        min_width: i32,
    ) {
        self.active_tag.set(Some(tag));
        self.panel.set_size_request(min_width, -1);
        let pt_x = if align_right {
            anchor.width() as f32
        } else {
            0.0
        };
        let pt = gtk::graphene::Point::new(pt_x, anchor.height() as f32);
        if let Some(mapped) = anchor.compute_point(wrap, &pt) {
            let raw_left = if align_right {
                mapped.x() as i32 - min_width
            } else {
                mapped.x() as i32
            };
            let max_left = (wrap.width() - min_width - 4).max(4);
            let left = if wrap.width() > 0 {
                raw_left.clamp(4, max_left)
            } else {
                raw_left.max(4)
            };
            let top = (mapped.y() as i32 + 4).max(4);
            self.panel.set_margin_start(left);
            self.panel.set_margin_top(top);
        }
        self.backdrop.set_visible(true);
        self.panel.set_visible(true);
    }
}

#[derive(Clone)]
pub(super) struct WrappingEntry {
    pub(super) view: gtk::TextView,
}

impl WrappingEntry {
    pub(super) fn new(extra_class: &str) -> Self {
        let view = gtk::TextView::new();
        view.add_css_class("path-wrap-entry");
        view.add_css_class(extra_class);
        view.set_wrap_mode(gtk::WrapMode::Char);
        view.set_accepts_tab(false);
        view.set_hexpand(true);
        view.set_vexpand(false);
        view.set_valign(gtk::Align::Center);
        let (v_pad, h_pad) = if extra_class == "decal-query-entry" {
            (5, 8)
        } else {
            (3, 6)
        };
        view.set_top_margin(v_pad);
        view.set_bottom_margin(v_pad);
        view.set_left_margin(h_pad);
        view.set_right_margin(h_pad);
        let sanitizing = Rc::new(Cell::new(false));
        view.buffer().connect_insert_text(move |buf, iter, text| {
            if sanitizing.get() || !text.contains(['\r', '\n']) {
                return;
            }
            let clean = strip_line_breaks(text);
            sanitizing.set(true);
            if !clean.is_empty() {
                buf.insert(iter, &clean);
            }
            sanitizing.set(false);
            buf.stop_signal_emission_by_name("insert-text");
        });
        Self { view }
    }

    pub(super) fn text(&self) -> String {
        let buf = self.view.buffer();
        let (start, end) = buf.bounds();
        buf.text(&start, &end, false).to_string()
    }

    pub(super) fn set_text(&self, raw: &str) {
        let clean = strip_line_breaks(raw);
        self.view.buffer().set_text(&clean);
    }

    pub(super) fn grab_focus(&self) -> bool {
        self.view.grab_focus()
    }

    pub(super) fn set_visible(&self, visible: bool) {
        self.view.set_visible(visible);
    }

    pub(super) fn set_sensitive(&self, sensitive: bool) {
        self.view.set_sensitive(sensitive);
    }

    pub(super) fn set_editable(&self, editable: bool) {
        self.view.set_editable(editable);
        self.view.set_cursor_visible(editable);
    }

    pub(super) fn add_controller(&self, ctrl: impl IsA<gtk::EventController>) {
        self.view.add_controller(ctrl);
    }

    pub(super) fn connect_changed(&self, cb: impl Fn(&Self) + 'static) {
        let this = self.clone();
        self.view.buffer().connect_changed(move |_| cb(&this));
    }

    pub(super) fn connect_activate(&self, cb: impl Fn() + 'static) {
        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        key.connect_key_pressed(move |_, keyval, _, _| {
            if matches!(keyval, gdk::Key::Return | gdk::Key::KP_Enter) {
                cb();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.view.add_controller(key);
    }
}

pub(super) struct DirCompletion {
    pub(super) panel: gtk::Box,
    list: gtk::Box,
    pub(super) items: RefCell<Vec<(String, gtk::Button)>>,
    selected: Cell<Option<usize>>,
}

impl DirCompletion {
    pub(super) fn new(wrap: &gtk::Overlay) -> Self {
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("path-floating-menu");
        panel.set_halign(gtk::Align::Start);
        panel.set_valign(gtk::Align::Start);
        panel.set_can_focus(false);
        panel.set_visible(false);

        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let scroller = gtk::ScrolledWindow::builder()
            .propagate_natural_height(true)
            .max_content_height(190)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(&list)
            .build();
        panel.append(&scroller);
        wrap.add_overlay(&panel);

        Self {
            panel,
            list,
            items: RefCell::new(Vec::new()),
            selected: Cell::new(None),
        }
    }

    pub(super) fn close(&self) {
        self.selected.set(None);
        self.panel.set_visible(false);
    }

    fn set_selected(&self, idx: Option<usize>) {
        self.selected.set(idx);
        for (i, (_, btn)) in self.items.borrow().iter().enumerate() {
            set_class(btn, "path-cand-opt-selected", idx == Some(i));
        }
    }

    pub(super) fn move_selection(&self, delta: isize) {
        let len = self.items.borrow().len();
        if len == 0 {
            self.set_selected(None);
            return;
        }
        let next = match self.selected.get() {
            None if delta >= 0 => 0,
            None => len - 1,
            Some(cur) => {
                (cur as isize + delta).rem_euclid(len as isize) as usize
            }
        };
        self.set_selected(Some(next));
    }

    pub(super) fn pick_selected(&self) -> Option<String> {
        let idx = self.selected.get()?;
        let path = self.items.borrow().get(idx)?.0.clone();
        self.close();
        Some(path)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn refresh(
        &self,
        anchor: &gtk::Entry,
        wrap: &gtk::Overlay,
        env: &dyn PathEnv,
        drv: &str,
        query: &str,
        force_open: bool,
        on_pick: impl Fn(String) + Clone + 'static,
    ) {
        let all = relative_dirs_for_drv(env, drv);
        let matches = filter_dir_candidates(&all, query);
        let exact_only =
            !force_open && matches.len() == 1 && matches[0] == query.trim();
        if matches.is_empty() || exact_only {
            clear(&self.list);
            self.items.borrow_mut().clear();
            self.close();
            return;
        }

        clear(&self.list);
        let mut next_items = Vec::with_capacity(matches.len());
        for cand in matches {
            let opt = gtk::Button::new();
            opt.add_css_class("path-cand-opt");
            opt.set_focusable(false);
            opt.set_focus_on_click(false);
            opt.set_cursor_from_name(Some("pointer"));
            let lbl = gtk::Label::new(None);
            lbl.set_markup(&highlight_dir_markup(&cand, query));
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(pango::EllipsizeMode::Middle);
            opt.set_child(Some(&lbl));
            let cb = on_pick.clone();
            let picked = cand.clone();
            opt.connect_clicked(move |_| cb(picked.clone()));
            self.list.append(&opt);
            next_items.push((cand, opt));
        }
        self.items.replace(next_items);
        self.set_selected(force_open.then_some(0));
        let width = anchor.width().max(260);
        self.panel.set_size_request(width, -1);
        if anchor.is_mapped() {
            let pt = gtk::graphene::Point::new(0.0, anchor.height() as f32);
            if let Some(mapped) = anchor.compute_point(wrap, &pt) {
                let max_left = (wrap.width() - width - 4).max(4);
                let left = if wrap.width() > 0 {
                    (mapped.x() as i32).clamp(4, max_left)
                } else {
                    (mapped.x() as i32).max(4)
                };
                self.panel.set_margin_start(left);
                self.panel.set_margin_top((mapped.y() as i32 + 4).max(4));
            }
            self.panel.set_visible(true);
        }
    }
}

pub(super) struct PassiveCheckRow {
    pub(super) root: gtk::Box,
    glyph: gtk::Label,
    pub(super) text: gtk::Label,
}

impl PassiveCheckRow {
    pub(super) fn new(is_err: bool) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        root.add_css_class("path-check-passive");
        root.add_css_class("path-check-hl-base");
        root.set_halign(gtk::Align::Fill);
        root.add_css_class(if is_err {
            "path-check-err"
        } else {
            "path-check-ok"
        });
        let glyph = gtk::Label::new(Some(if is_err { "!" } else { "✓" }));
        glyph.add_css_class("path-check-glyph");
        glyph.set_size_request(14, 14);
        glyph.set_halign(gtk::Align::Center);
        glyph.set_valign(gtk::Align::Center);
        let text = gtk::Label::new(None);
        text.add_css_class("path-check-text");
        text.set_halign(gtk::Align::Start);
        text.set_xalign(0.0);
        text.set_wrap(true);
        text.set_wrap_mode(pango::WrapMode::WordChar);
        text.set_selectable(is_err);
        root.append(&glyph);
        root.append(&text);
        Self { root, glyph, text }
    }

    pub(super) fn set_state(&self, ok: bool, label: &str) {
        set_class(&self.root, "path-check-ok", ok);
        set_class(&self.root, "path-check-err", !ok);
        self.glyph.set_text(if ok { "✓" } else { "!" });
        self.text.set_text(label);
        self.text.set_selectable(!ok);
    }

    pub(super) fn set_jumpable(&self, active: bool) {
        set_class(&self.root, "path-check-jumpable", active);
        self.root.set_cursor_from_name(active.then_some("pointer"));
        self.root.set_tooltip_text(
            active.then_some("クリックで該当行へジャンプ（複数件は巡回）"),
        );
        if active {
            self.text.set_selectable(false);
        }
    }
}

pub(super) fn make_jump_btn() -> gtk::Button {
    let btn = gtk::Button::with_label("↗");
    btn.add_css_class("path-check-jump-btn");
    btn.set_tooltip_text(Some("該当行へジャンプ（複数件は巡回）"));
    btn.set_valign(gtk::Align::Center);
    btn.set_cursor_from_name(Some("pointer"));
    btn.set_visible(false);
    btn
}

pub(super) struct InteractiveCheckRow {
    pub(super) btn: gtk::Button,
    glyph: gtk::Label,
    text: gtk::Label,
    active: Rc<Cell<bool>>,
}

impl InteractiveCheckRow {
    pub(super) fn new(neutral: bool) -> Self {
        let btn = gtk::Button::new();
        btn.add_css_class("path-check-btn");
        btn.add_css_class(if neutral {
            "path-check-neutral"
        } else {
            "path-check-warn"
        });
        btn.set_halign(gtk::Align::Fill);
        btn.set_cursor_from_name(Some("pointer"));

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let glyph = gtk::Label::new(None);
        glyph.add_css_class("path-check-glyph");
        glyph.add_css_class("path-check-box");
        glyph.add_css_class(if neutral {
            "path-check-box-neutral"
        } else {
            "path-check-box-warn"
        });
        glyph.set_size_request(14, 14);
        glyph.set_halign(gtk::Align::Center);
        glyph.set_valign(gtk::Align::Center);
        glyph.set_xalign(0.5);
        glyph.set_yalign(0.5);

        let text = gtk::Label::new(None);
        text.add_css_class("path-check-text");
        text.set_halign(gtk::Align::Start);
        text.set_xalign(0.0);
        text.set_wrap(true);
        text.set_wrap_mode(pango::WrapMode::WordChar);

        row.append(&glyph);
        row.append(&text);
        btn.set_child(Some(&row));

        Self {
            btn,
            glyph,
            text,
            active: Rc::new(Cell::new(false)),
        }
    }

    pub(super) fn set_label(&self, label: &str) {
        self.text.set_text(label);
    }

    pub(super) fn set_active(&self, on: bool) {
        self.active.set(on);
        self.glyph.set_text(if on { "✓" } else { "" });
        set_class(&self.glyph, "path-check-box-checked", on);
        set_class(&self.btn, "path-check-row-checked", on);
    }

    pub(super) fn connect_toggled(&self, cb: impl Fn(bool) + 'static) {
        let active = self.active.clone();
        let glyph = self.glyph.downgrade();
        let btn_weak = self.btn.downgrade();
        self.btn.connect_clicked(move |_| {
            let next = !active.get();
            active.set(next);
            if let Some(g) = glyph.upgrade() {
                g.set_text(if next { "✓" } else { "" });
                set_class(&g, "path-check-box-checked", next);
            }
            if let Some(btn) = btn_weak.upgrade() {
                set_class(&btn, "path-check-row-checked", next);
            }
            cb(next);
        });
    }
}

pub(super) struct InlineChoiceRow<T: Copy + PartialEq + 'static> {
    pub(super) root: gtk::Box,
    glyph: gtk::Label,
    prefix: gtk::Label,
    pub(super) buttons: Vec<(T, gtk::Button, Option<gtk::Label>)>,
    pub(super) jump_btn: gtk::Button,
}

impl<T: Copy + PartialEq + 'static> InlineChoiceRow<T> {
    pub(super) fn new(options: &[(T, &str)], suffix: &str) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        root.add_css_class("path-choice-row");
        root.add_css_class("path-check-hl-base");
        root.set_halign(gtk::Align::Fill);

        let glyph = gtk::Label::new(None);
        glyph.add_css_class("path-check-glyph");
        glyph.add_css_class("path-check-box");
        glyph.add_css_class("path-check-box-warn");
        glyph.set_size_request(14, 14);
        glyph.set_halign(gtk::Align::Center);
        glyph.set_valign(gtk::Align::Center);
        glyph.set_xalign(0.5);
        glyph.set_yalign(0.5);

        let prefix = gtk::Label::new(None);
        prefix.add_css_class("path-check-text");
        prefix.set_halign(gtk::Align::Start);
        prefix.set_xalign(0.0);

        let seg = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        seg.add_css_class("path-choice-inline");
        seg.set_valign(gtk::Align::Center);

        let open_lbl = gtk::Label::new(Some("["));
        open_lbl.add_css_class("path-choice-punct");
        open_lbl.set_margin_end(2);
        seg.append(&open_lbl);

        let mut buttons = Vec::with_capacity(options.len());
        for (idx, &(val, label)) in options.iter().enumerate() {
            let sep_before = if idx > 0 {
                let sep = gtk::Label::new(Some("|"));
                sep.add_css_class("path-choice-punct");
                sep.set_margin_start(2);
                sep.set_margin_end(2);
                seg.append(&sep);
                Some(sep)
            } else {
                None
            };
            let btn = gtk::Button::with_label(label);
            btn.add_css_class("path-choice-opt");
            btn.set_cursor_from_name(Some("pointer"));
            seg.append(&btn);
            buttons.push((val, btn, sep_before));
        }

        let close_lbl = gtk::Label::new(Some("]"));
        close_lbl.add_css_class("path-choice-punct");
        close_lbl.set_margin_start(2);
        seg.append(&close_lbl);

        let suffix_lbl = gtk::Label::new(Some(suffix));
        suffix_lbl.add_css_class("path-check-text");
        suffix_lbl.set_halign(gtk::Align::Start);
        suffix_lbl.set_xalign(0.0);

        let jump_btn = make_jump_btn();

        root.append(&glyph);
        root.append(&prefix);
        root.append(&seg);
        root.append(&suffix_lbl);
        root.append(&jump_btn);

        Self {
            root,
            glyph,
            prefix,
            buttons,
            jump_btn,
        }
    }

    pub(super) fn sync(
        &self,
        prefix_text: &str,
        visible_values: &[T],
        selected: Option<T>,
    ) {
        self.prefix.set_text(prefix_text);
        let done = selected.is_some();
        self.glyph.set_text(if done { "✓" } else { "" });
        set_class(&self.glyph, "path-check-box-checked", done);
        set_class(&self.root, "path-choice-row-done", done);

        let mut saw_visible = false;
        for (val, btn, sep_before) in &self.buttons {
            let is_vis = visible_values.contains(val);
            btn.set_visible(is_vis);
            if let Some(sep) = sep_before {
                sep.set_visible(is_vis && saw_visible);
            }
            if !is_vis {
                continue;
            }
            saw_visible = true;
            let is_sel = selected == Some(*val);
            let is_dim = selected.is_some() && !is_sel;
            set_class(btn, "path-choice-selected", is_sel);
            set_class(btn, "path-choice-dim", is_dim);
        }
    }

    pub(super) fn connect_selected(&self, cb: impl Fn(T) + Clone + 'static) {
        for &(val, ref btn, _) in &self.buttons {
            let cb = cb.clone();
            btn.connect_clicked(move |_| cb(val));
        }
    }
}

pub(super) struct ConflictSlot {
    pub(super) root: gtk::Box,
    pub(super) passive_row: PassiveCheckRow,
    overwrite_line: gtk::Box,
    pub(super) overwrite_row: InteractiveCheckRow,
    pub(super) overwrite_jump_btn: gtk::Button,
    pub(super) choice_row: InlineChoiceRow<PathConflictChoice>,
    pub(super) single_toggle_choice: Cell<PathConflictChoice>,
}

impl ConflictSlot {
    pub(super) fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("path-check-hl-base");
        root.set_halign(gtk::Align::Fill);
        let passive_row = PassiveCheckRow::new(false);
        passive_row.root.remove_css_class("path-check-hl-base");
        let overwrite_row = InteractiveCheckRow::new(false);
        let overwrite_jump_btn = make_jump_btn();
        let overwrite_line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        overwrite_line.set_halign(gtk::Align::Fill);
        overwrite_line.append(&overwrite_row.btn);
        overwrite_line.append(&overwrite_jump_btn);
        let choice_row = InlineChoiceRow::new(
            &[
                (PathConflictChoice::Rename, "Rename"),
                (PathConflictChoice::Overwrite, "上書き"),
                (PathConflictChoice::Skip, "Skip"),
            ],
            "します",
        );
        choice_row.root.remove_css_class("path-check-hl-base");
        root.append(&passive_row.root);
        root.append(&overwrite_line);
        root.append(&choice_row.root);
        Self {
            root,
            passive_row,
            overwrite_line,
            overwrite_row,
            overwrite_jump_btn,
            choice_row,
            single_toggle_choice: Cell::new(PathConflictChoice::Overwrite),
        }
    }

    pub(super) fn sync_ok(&self, label: &str) {
        self.passive_row.set_state(true, label);
        self.passive_row.root.set_visible(true);
        self.overwrite_line.set_visible(false);
        self.choice_row.root.set_visible(false);
    }

    pub(super) fn sync_error(&self, label: &str) {
        self.passive_row.set_state(false, label);
        self.passive_row.root.set_visible(true);
        self.overwrite_line.set_visible(false);
        self.choice_row.root.set_visible(false);
    }

    pub(super) fn sync_single_toggle(
        &self,
        label: &str,
        choice: PathConflictChoice,
        active: bool,
        show_jump: bool,
    ) {
        self.single_toggle_choice.set(choice);
        self.passive_row.root.set_visible(false);
        self.choice_row.root.set_visible(false);
        self.overwrite_row.set_label(label);
        self.overwrite_row.set_active(active);
        self.overwrite_jump_btn.set_visible(show_jump);
        self.overwrite_line.set_visible(true);
    }

    pub(super) fn sync_multi_choice(
        &self,
        prefix: &str,
        visible: &[PathConflictChoice],
        selected: Option<PathConflictChoice>,
    ) {
        self.passive_row.root.set_visible(false);
        self.overwrite_line.set_visible(false);
        self.choice_row.sync(prefix, visible, selected);
        self.choice_row.root.set_visible(true);
    }
}

pub(super) struct CheckSlot {
    pub(super) root: gtk::Box,
    ok_row: PassiveCheckRow,
    toggle_line: gtk::Box,
    pub(super) toggle_row: InteractiveCheckRow,
    pub(super) jump_btn: gtk::Button,
}

impl CheckSlot {
    pub(super) fn new(neutral: bool) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("path-check-hl-base");
        root.set_halign(gtk::Align::Fill);
        let ok_row = PassiveCheckRow::new(false);
        ok_row.root.remove_css_class("path-check-hl-base");
        let toggle_row = InteractiveCheckRow::new(neutral);
        let jump_btn = make_jump_btn();
        let toggle_line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        toggle_line.set_halign(gtk::Align::Fill);
        toggle_line.append(&toggle_row.btn);
        toggle_line.append(&jump_btn);
        root.append(&ok_row.root);
        root.append(&toggle_line);
        Self {
            root,
            ok_row,
            toggle_line,
            toggle_row,
            jump_btn,
        }
    }

    pub(super) fn sync(&self, interactive: bool, label: &str, active: bool) {
        if !interactive {
            self.ok_row.set_state(true, label);
            self.ok_row.root.set_visible(true);
            self.toggle_line.set_visible(false);
            return;
        }
        self.ok_row.root.set_visible(false);
        self.toggle_row.set_label(label);
        self.toggle_row.set_active(active);
        self.toggle_line.set_visible(true);
    }
}

pub(super) fn build_header(
    show_back: bool,
    initial_op: OpKind,
) -> (
    gtk::CenterBox,
    gtk::ToggleButton,
    gtk::ToggleButton,
    Option<gtk::Button>,
) {
    let header = gtk::CenterBox::new();
    let op_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    op_row.set_halign(gtk::Align::Center);
    let prefix_lbl = gtk::Label::new(Some("ファイルを"));
    prefix_lbl.add_css_class("path-header-text");
    let move_btn = gtk::ToggleButton::with_label("移動");
    move_btn.set_widget_name("path-card-op-move");
    move_btn.add_css_class("decal-type-toggle");
    let slash_lbl = gtk::Label::new(Some("/"));
    slash_lbl.add_css_class("path-header-text");
    let copy_btn = gtk::ToggleButton::with_label("コピー");
    copy_btn.set_widget_name("path-card-op-copy");
    copy_btn.add_css_class("decal-type-toggle");
    copy_btn.set_group(Some(&move_btn));
    move_btn.set_active(initial_op == OpKind::Move);
    copy_btn.set_active(initial_op == OpKind::Copy);
    op_row.append(&prefix_lbl);
    op_row.append(&move_btn);
    op_row.append(&slash_lbl);
    op_row.append(&copy_btn);
    header.set_center_widget(Some(&op_row));

    if !show_back {
        return (header, move_btn, copy_btn, None);
    }
    let back = gtk::Button::with_label("← 戻る");
    back.set_widget_name("path-card-back-btn");
    back.add_css_class("dir-drop-back-btn");
    back.set_halign(gtk::Align::Start);
    header.set_start_widget(Some(&back));
    (header, move_btn, copy_btn, Some(back))
}

/// Build a compact passive Path Card preview for the dir-drop chooser card.
pub fn build_path_card_preview(
    from: &DecalSide,
    to: &DecalSide,
    dest_dir: &Path,
    can_move: bool,
    skipped_non_file: usize,
) -> gtk::Box {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.add_css_class("path-card");

    let (dir_cards, count_lbl) = build_direction_cards(from, to, true);
    count_lbl.set_visible(false);
    body.append(&dir_cards);

    let dest_lbl = gtk::Label::new(Some(&dest_dir.display().to_string()));
    dest_lbl.add_css_class("dir-drop-dest-path");
    dest_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
    dest_lbl.set_max_width_chars(30);
    dest_lbl.set_halign(gtk::Align::Center);
    body.append(&dest_lbl);

    let op_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    op_row.set_halign(gtk::Align::Center);
    let move_btn = gtk::ToggleButton::with_label("移動");
    move_btn.add_css_class("decal-type-toggle");
    let copy_btn = gtk::ToggleButton::with_label("コピー");
    copy_btn.add_css_class("decal-type-toggle");
    copy_btn.set_group(Some(&move_btn));
    move_btn.set_active(can_move);
    copy_btn.set_active(!can_move);
    if !can_move {
        move_btn.add_css_class("dir-drop-op-disabled");
    }
    op_row.append(&move_btn);
    op_row.append(&copy_btn);
    body.append(&op_row);

    let checklist = gtk::Box::new(gtk::Orientation::Vertical, 2);
    checklist.add_css_class("path-checklist");
    let ok_from = PassiveCheckRow::new(false);
    ok_from.set_state(true, "From があります");
    checklist.append(&ok_from.root);
    let ok_dir = PassiveCheckRow::new(false);
    ok_dir.set_state(true, "dir があります");
    checklist.append(&ok_dir.root);
    if skipped_non_file > 0 {
        let note = gtk::Label::new(Some(&format!(
            "※ 実ファイルのない {skipped_non_file} 件は対象外"
        )));
        note.add_css_class("path-check-note");
        note.set_halign(gtk::Align::Start);
        checklist.append(&note);
    }
    body.append(&checklist);
    body
}

#[allow(dead_code)]
pub(super) fn conflict_choice_is_rename(
    choice: Option<PathConflictChoice>,
    conflict: Option<TargetConflict>,
) -> bool {
    choice == Some(PathConflictChoice::Rename) && conflict.is_some()
}
