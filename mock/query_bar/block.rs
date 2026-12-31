use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use super::{
    block_has_parts, is_operator, is_paren, operators, parse_query_tree,
    part_candidate_query, part_text, replace_block_part,
    split_comparison_label, validate, BlockPart, QueryElem, QueryFunc,
};
use crate::app::Msg;
use crate::domain::identicon::{
    is_always_icon_label, parse_origin_id_label, unquote_label, CompactSlot,
};
use crate::domain::tags::parse_tag;
use crate::domain::QueryCompleter;
use crate::kit::dnd::{self, Origin, Payload, Zone};
use crate::kit::identicon::{label_identicon_widget, origin_id_widget};
use crate::kit::tag_shape::{
    make_inline_entry, BracketFrame, BracketStyle, HalfEditMode, TagShape,
    TagShapeKind, TagShapeStyle,
};
use crate::kit::{clear, func_menu_content, scrolled, style, UiShell};

const BRACKET_MIN_H: i32 = 37;

fn payload(token: &str, index: usize) -> Option<Payload> {
    let origin = Origin::Block(index);
    if let Some(tag) = parse_tag(token) {
        return Some(Payload::Tag(tag, origin));
    }
    let type_name = token.strip_suffix(':')?;
    // Invalid type tokens must not construct draggable Type payloads.
    validate(token).ok()?;
    Some(Payload::Type(TagType::from(type_name), origin))
}

fn fill_candidates(
    list: &gtk::Box,
    shell: &UiShell,
    completer: &dyn QueryCompleter,
    index: usize,
    token: &str,
    part: BlockPart,
    typed: &str,
) {
    clear(list);
    let query = part_candidate_query(token, part, typed);
    let values = completer.panel_candidates(&query);
    if values.is_empty() {
        list.append(&gtk::Label::new(Some("候補なし")));
    }
    for value in values {
        let next = replace_block_part(token, part, &value);
        let replace = Msg::ReplaceBlock(index, next);
        list.append(&shell.panel.button(&value, &shell.tx, replace));
    }
}

fn operand_panel_body(
    content: &gtk::Box,
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
    part: BlockPart,
    typed: &str,
) -> (gtk::Box, gtk::Label) {
    let err_label = gtk::Label::new(None);
    err_label.set_widget_name("block-edit-error");
    err_label.add_css_class("error");
    err_label.set_halign(gtk::Align::Start);
    err_label.set_xalign(0.0);
    err_label.set_wrap(true);
    err_label.set_max_width_chars(34);
    err_label.set_visible(false);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    fill_candidates(
        list.as_ref(),
        shell,
        completer.as_ref(),
        index,
        token,
        part,
        typed,
    );
    content.append(&err_label);
    let scroller = scrolled(&list, false);
    scroller.set_size_request(260, 170);
    content.append(&scroller);
    if let Some(tag) = parse_tag(token) {
        let staged = Payload::Tag(tag, Origin::Block(index));
        let stage = Msg::Dropped(staged, Zone::Stage);
        let button = shell.panel.button("↓ 下ペインへ仮置き", &shell.tx, stage);
        content.append(&button);
    }
    (list, err_label)
}

fn operand_panel(
    content: &gtk::Box,
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
    part: BlockPart,
) {
    let entry = gtk::Entry::new();
    entry.set_text(part_text(token, part));
    content.append(&entry);
    let (list, err_label) =
        operand_panel_body(content, shell, completer, index, token, part, "");
    let (filling, comp_c, shown, text, err_clear) = (
        shell.clone(),
        completer.clone(),
        list,
        token.to_string(),
        err_label.downgrade(),
    );
    entry.connect_changed(move |entry| {
        if let Some(err) = err_clear.upgrade() {
            err.set_visible(false);
        }
        let typed = entry.text();
        fill_candidates(
            &shown,
            &filling,
            comp_c.as_ref(),
            index,
            &text,
            part,
            &typed,
        );
    });
    let (committing, text, err_show) =
        (shell.clone(), token.to_string(), err_label.downgrade());
    entry.connect_activate(move |entry| {
        let next = replace_block_part(&text, part, &entry.text());
        if let Err(msg) = validate(&next) {
            if let Some(err) = err_show.upgrade() {
                err.set_text(&msg);
                err.set_visible(true);
            }
            return;
        }
        committing.panel.close();
        committing.tx.emit(Msg::ReplaceBlock(index, next));
    });
}

fn append_func_replacements(
    content: &gtk::Box,
    shell: &UiShell,
    index: usize,
    current: QueryFunc,
) {
    for func in QueryFunc::ALL {
        if func == QueryFunc::Id {
            continue;
        }
        let Some(open) = func.open_token() else {
            continue;
        };
        let msg = Msg::ReplaceBlock(index, open.to_string());
        let btn = if let Some(row) = func_menu_content(func, 14) {
            shell.panel.widget_button(&row, &shell.tx, msg)
        } else {
            shell.panel.button(func.menu_label(), &shell.tx, msg)
        };
        if func == current {
            btn.add_css_class("tag-chip-selected");
        }
        content.append(&btn);
    }
}

pub(super) fn panel_content(
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
    part: BlockPart,
) -> gtk::Box {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    if is_operator(token) {
        for operator in operators() {
            let replace = Msg::ReplaceBlock(index, operator.clone());
            content.append(&shell.panel.button(&operator, &shell.tx, replace));
        }
        return content;
    }
    if let Some(func) = QueryFunc::from_open_token(token) {
        if func != QueryFunc::Paren {
            append_func_replacements(&content, shell, index, func);
        }
    } else if !is_paren(token) {
        operand_panel(&content, shell, completer, index, token, part);
    }
    let delete = Msg::DeleteBlock(index);
    content.append(&shell.panel.button("✖ 削除", &shell.tx, delete));
    content
}

fn candidate_popover_content(
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
    part: BlockPart,
    typed: &str,
) -> (gtk::Box, gtk::Box, gtk::Label) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let (list, err_label) = operand_panel_body(
        &content, shell, completer, index, token, part, typed,
    );
    let delete = Msg::DeleteBlock(index);
    content.append(&shell.panel.button("✖ 削除", &shell.tx, delete));
    (content, list, err_label)
}

fn restore_half(
    shape: &TagShape,
    part: BlockPart,
    orig: &gtk::Widget,
    base_style: TagShapeStyle,
) {
    match part {
        BlockPart::Type => shape.set_type_child(Some(orig)),
        BlockPart::Label => shape.set_label_child(Some(orig)),
        BlockPart::Whole => shape.set_single_child(Some(orig)),
    }
    shape.set_style(base_style);
}

#[allow(clippy::too_many_arguments)]
fn start_inline_part_edit(
    shape: &TagShape,
    base_style: TagShapeStyle,
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
    part: BlockPart,
    orig_child: &gtk::Widget,
) {
    let pal = style::tag_palette();
    let mode = match part {
        BlockPart::Type => HalfEditMode::EditType,
        BlockPart::Label => HalfEditMode::EditLabel,
        BlockPart::Whole => HalfEditMode::None,
    };
    if mode != HalfEditMode::None {
        shape
            .set_style(base_style.with_half_edit(mode, pal.half_edit_stroke()));
    } else {
        shape.set_style(pal.selected_neutral());
    }
    let raw_part = part_text(token, part);
    let initial = if part == BlockPart::Label {
        if let Some((op, val)) = split_comparison_label(raw_part) {
            format!("{op}{val}")
        } else {
            raw_part.to_string()
        }
    } else {
        raw_part.to_string()
    };
    let entry = make_inline_entry(&initial, "tag-shape-md");
    match part {
        BlockPart::Type => shape.set_type_child(Some(&entry)),
        BlockPart::Label => shape.set_label_child(Some(&entry)),
        BlockPart::Whole => shape.set_single_child(Some(&entry)),
    }

    let (popover, list, err_label) =
        candidate_popover_content(shell, completer, index, token, part, "");
    let shape_w = shape.downgrade();
    let orig_w = orig_child.downgrade();
    let restore: Rc<dyn Fn()> = Rc::new(move || {
        if let (Some(sh), Some(orig)) = (shape_w.upgrade(), orig_w.upgrade()) {
            restore_half(&sh, part, &orig, base_style);
        }
    });
    let panel_w = shell.panel.downgrade();
    let restore_esc = restore.clone();
    let key_ctrl = gtk::EventControllerKey::new();
    key_ctrl.connect_key_pressed(move |_, keyval, _, _| {
        if keyval == gdk::Key::Escape {
            restore_esc();
            if let Some(p) = panel_w.upgrade() {
                p.set_inline_cancel(None);
                p.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    entry.add_controller(key_ctrl);

    let (fill_tx, comp_c, shown, text, err_clear) = (
        shell.clone(),
        completer.clone(),
        list,
        token.to_string(),
        err_label.downgrade(),
    );
    entry.connect_changed(move |e| {
        if let Some(err) = err_clear.upgrade() {
            err.set_visible(false);
        }
        fill_candidates(
            &shown,
            &fill_tx,
            comp_c.as_ref(),
            index,
            &text,
            part,
            &e.text(),
        );
    });
    let (committing, text, err_show) =
        (shell.clone(), token.to_string(), err_label.downgrade());
    entry.connect_activate(move |e| {
        let next = replace_block_part(&text, part, &e.text());
        if let Err(msg) = validate(&next) {
            if let Some(err) = err_show.upgrade() {
                err.set_text(&msg);
                err.set_visible(true);
            }
            return;
        }
        committing.panel.set_inline_cancel(None);
        committing.panel.close();
        committing.tx.emit(Msg::ReplaceBlock(index, next));
    });

    shell.panel.set_inline_cancel(Some(restore));
    shell.panel.open_inline_candidates(shape, &popover);
    entry.grab_focus();
}

fn select_on_press(
    root: &impl IsA<gtk::Widget>,
    index: usize,
    shell: &UiShell,
) {
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let tx = shell.tx.clone();
    click.connect_pressed(move |gesture, _, _, _| {
        let extend = gesture
            .current_event_state()
            .contains(gdk::ModifierType::SHIFT_MASK);
        if extend {
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
        tx.emit(Msg::SelectBlock(index, extend));
    });
    root.add_controller(click);
}

fn block_context_menu(
    root: &impl IsA<gtk::Widget>,
    index: usize,
    token: &str,
    shell: &UiShell,
) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    let panel = shell.panel.downgrade();
    let tx = shell.tx.clone();
    let anchor = root.downgrade();
    let func_title =
        QueryFunc::from_open_token(token).filter(|f| *f != QueryFunc::Paren);
    let copy = parse_tag(token).map(|tag| tag.to_string());
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let (Some(panel), Some(anchor)) = (panel.upgrade(), anchor.upgrade())
        else {
            return;
        };
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        if let Some(func) = func_title {
            let header: gtk::Widget =
                if let Some(row) = func_menu_content(func, 14) {
                    row.upcast()
                } else {
                    gtk::Label::new(Some(func.menu_label())).upcast()
                };
            header.set_widget_name("block-func-menu-title");
            header.add_css_class("click-mode-menu-header");
            menu.append(&header);
        }
        if let Some(text) = &copy {
            menu.append(&panel.button(
                "コピー",
                &tx,
                Msg::CopyText(text.clone()),
            ));
        }
        menu.append(&panel.button("削除", &tx, Msg::DeleteBlock(index)));
        panel.open(&anchor, x, y, &menu);
    });
    root.add_controller(click);
}

/// Query-bar token widget with switchable text/identicon label view.
pub struct BlockView {
    pub root: gtk::Box,
    indices: Vec<usize>,
    shapes: Vec<(TagShape, TagShapeStyle)>,
    label_widget: Option<gtk::Widget>,
    icon_widget: Option<gtk::Widget>,
    slot: CompactSlot,
}

impl BlockView {
    /// Width and label-length metrics for compaction planning.
    pub fn slot(&self) -> CompactSlot {
        self.slot
    }

    /// Token indices represented by this view.
    pub(super) fn token_indices(&self) -> &[usize] {
        &self.indices
    }

    /// Apply Lv.3 selection styling to inner shapes.
    pub(super) fn set_selected(&self, selected: bool) {
        let pal = style::tag_palette();
        for (shape, base) in &self.shapes {
            let next = if selected {
                if shape.kind() == TagShapeKind::Tag {
                    pal.split_selected()
                } else {
                    pal.selected()
                }
            } else {
                *base
            };
            shape.set_style(next);
        }
    }

    /// Apply error styling to inner shapes.
    pub(super) fn set_error(&self, invalid: bool) {
        let pal = style::tag_palette();
        if invalid {
            for (shape, _) in &self.shapes {
                shape.set_style(pal.error());
            }
        }
    }

    /// Show either the full label text or the deterministic identicon.
    pub fn set_compacted(&self, compact: bool) {
        if let Some(label) = &self.label_widget {
            if label.is_visible() != !compact {
                label.set_visible(!compact);
            }
        }
        if let Some(icon) = &self.icon_widget {
            if icon.is_visible() != compact {
                icon.set_visible(compact);
            }
        }
    }
}

pub(super) struct BracketHandle {
    frame: BracketFrame,
    collapsed_left: u8,
    collapsed_right: u8,
    collapsed_pad_l: i32,
    collapsed_pad_r: i32,
    expanded_pad_l: i32,
    expanded_pad_r: i32,
}

impl BracketHandle {
    pub(super) fn set_expanded(&self, expanded: bool) {
        if expanded {
            self.frame.set_edge_merges(1, 1);
            self.frame
                .set_padding_h(self.expanded_pad_l, self.expanded_pad_r);
        } else {
            self.frame
                .set_edge_merges(self.collapsed_left, self.collapsed_right);
            self.frame
                .set_padding_h(self.collapsed_pad_l, self.collapsed_pad_r);
        }
    }
}

pub(super) struct BuiltQuery {
    pub(super) views: Vec<BlockView>,
    pub(super) brackets: Vec<BracketHandle>,
    pub(super) gap_widgets: Vec<gtk::Widget>,
}

fn build_label_content(
    type_name: &str,
    raw_label: &str,
) -> (gtk::Box, gtk::Widget, gtk::Widget, usize, bool) {
    let clean = unquote_label(raw_label);
    let label_chars = clean.chars().count();
    let always_compact = is_always_icon_label(type_name, clean);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    content.set_valign(gtk::Align::Center);
    let lbl: gtk::Widget = if let Some((origin, offset)) =
        parse_origin_id_label(type_name, clean)
    {
        origin_id_widget(origin, offset).upcast()
    } else {
        let l = gtk::Label::new(Some(raw_label));
        l.add_css_class("tag-shape-label");
        l.upcast()
    };
    let icon = label_identicon_widget(clean);
    icon.set_visible(false);
    content.append(&lbl);
    content.append(&icon);
    (content, lbl, icon.upcast(), label_chars, always_compact)
}

fn measure_block_slot(
    root: &gtk::Box,
    label_widget: &Option<gtk::Widget>,
    icon_widget: &Option<gtk::Widget>,
    label_chars: usize,
    always_compact: bool,
) -> CompactSlot {
    if let (Some(lbl), Some(icon)) = (label_widget, icon_widget) {
        lbl.set_visible(true);
        icon.set_visible(false);
        let (_, full_width, _, _) =
            root.measure(gtk::Orientation::Horizontal, -1);
        lbl.set_visible(false);
        icon.set_visible(true);
        let (_, compact_width, _, _) =
            root.measure(gtk::Orientation::Horizontal, -1);
        lbl.set_visible(!always_compact);
        icon.set_visible(always_compact);
        CompactSlot {
            full_width,
            compact_width,
            label_chars,
            compactable: true,
            always_compact,
        }
    } else {
        let (_, full_width, _, _) =
            root.measure(gtk::Orientation::Horizontal, -1);
        CompactSlot {
            full_width,
            compact_width: full_width,
            label_chars: 0,
            compactable: false,
            always_compact: false,
        }
    }
}

fn build_tag_shape_block(
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
) -> BlockView {
    let pal = style::tag_palette();
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.add_css_class("query-block");
    root.add_css_class("query-chip");
    root.add_css_class("tag-shape-host");
    root.add_css_class("tag-chip");
    root.set_tooltip_text(Some(&format!("{token}\nShift+クリックで範囲選択")));

    let mut label_widget: Option<gtk::Widget> = None;
    let mut icon_widget: Option<gtk::Widget> = None;
    let mut label_chars = 0usize;
    let mut always_compact = false;

    let (shape, base_style, type_orig, label_orig, whole_orig) =
        if block_has_parts(token) {
            let type_name = part_text(token, BlockPart::Type);
            let raw_label = part_text(token, BlockPart::Label);
            if raw_label.is_empty() {
                let st = pal.outline_default();
                let sh = TagShape::new(TagShapeKind::Type, 26.0);
                sh.add_css_class("tag-shape-md");
                sh.set_style(st);
                let ty = gtk::Label::new(Some(type_name));
                ty.add_css_class("tag-shape-type");
                sh.set_single_child(Some(&ty));
                (sh, st, None, None, Some(ty.upcast::<gtk::Widget>()))
            } else if type_name == "*" {
                let st = pal.outline_default();
                let sh = TagShape::new(TagShapeKind::Label, 26.0);
                sh.add_css_class("tag-shape-md");
                sh.set_style(st);
                let (content, lbl, icon, chars, always) =
                    build_label_content(type_name, raw_label);
                label_widget = Some(lbl);
                icon_widget = Some(icon);
                label_chars = chars;
                always_compact = always;
                sh.set_single_child(Some(&content));
                (sh, st, None, None, Some(content.upcast::<gtk::Widget>()))
            } else {
                let st = pal.split_chip();
                let sh = TagShape::new(TagShapeKind::Tag, 26.0);
                sh.add_css_class("tag-shape-md");
                sh.set_style(st);
                let ty = gtk::Label::new(Some(type_name));
                ty.add_css_class("tag-shape-type");
                sh.set_type_child(Some(&ty));
                let display_val = match split_comparison_label(raw_label) {
                    Some((op, val)) => {
                        let op_lbl = gtk::Label::new(Some(op));
                        op_lbl.add_css_class("tag-shape-split-op");
                        sh.set_split_child(Some(&op_lbl));
                        val
                    }
                    None => raw_label,
                };
                let (content, lbl, icon, chars, always) =
                    build_label_content(type_name, display_val);
                label_widget = Some(lbl);
                icon_widget = Some(icon);
                label_chars = chars;
                always_compact = always;
                sh.set_label_child(Some(&content));
                (
                    sh,
                    st,
                    Some(ty.upcast::<gtk::Widget>()),
                    Some(content.upcast::<gtk::Widget>()),
                    None,
                )
            }
        } else {
            let st = pal.outline_default();
            let sh = TagShape::new(TagShapeKind::Label, 26.0);
            sh.add_css_class("tag-shape-md");
            sh.set_style(st);
            let lbl = gtk::Label::new(Some(token));
            lbl.add_css_class("tag-shape-label");
            sh.set_single_child(Some(&lbl));
            (sh, st, None, None, Some(lbl.upcast::<gtk::Widget>()))
        };

    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let (sh_c, shell_c, comp_c, tok_c) = (
        shape.downgrade(),
        shell.clone(),
        completer.clone(),
        token.to_string(),
    );
    let (ty_w, lbl_w, wh_w) = (
        type_orig.map(|w| w.downgrade()),
        label_orig.map(|w| w.downgrade()),
        whole_orig.map(|w| w.downgrade()),
    );
    click.connect_released(move |gesture, _, x, _| {
        let Some(sh) = sh_c.upgrade() else {
            return;
        };
        if gesture
            .current_event_state()
            .contains(gdk::ModifierType::SHIFT_MASK)
        {
            return;
        }
        let target = if sh.kind() == TagShapeKind::Tag {
            if x < sh.split_x() {
                ty_w.as_ref()
                    .and_then(|w| w.upgrade())
                    .map(|w| (BlockPart::Type, w))
            } else {
                lbl_w
                    .as_ref()
                    .and_then(|w| w.upgrade())
                    .map(|w| (BlockPart::Label, w))
            }
        } else if sh.kind() == TagShapeKind::Type {
            wh_w.as_ref()
                .and_then(|w| w.upgrade())
                .map(|w| (BlockPart::Type, w))
        } else {
            wh_w.as_ref()
                .and_then(|w| w.upgrade())
                .map(|w| (BlockPart::Whole, w))
        };
        if let Some((part, orig)) = target {
            start_inline_part_edit(
                &sh, base_style, &shell_c, &comp_c, index, &tok_c, part, &orig,
            );
        }
    });
    shape.add_controller(click);
    select_on_press(&shape, index, shell);
    dnd::drop_target(&shape, &shell.tx, move || Zone::QueryBlock(index));
    block_context_menu(&shape, index, token, shell);
    if let Some(p) = payload(token, index) {
        dnd::chip_source(&shape, p, token);
    }

    root.append(&shape);
    let slot = measure_block_slot(
        &root,
        &label_widget,
        &icon_widget,
        label_chars,
        always_compact,
    );
    BlockView {
        root,
        indices: vec![index],
        shapes: vec![(shape, base_style)],
        label_widget,
        icon_widget,
        slot,
    }
}

fn build_op_block(shell: &UiShell, index: usize, token: &str) -> BlockView {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.add_css_class("query-block");
    root.add_css_class("op-chip");
    let btn = gtk::Button::with_label(token);
    btn.add_css_class("flat");
    btn.add_css_class("query-op-text");
    let (sh, tok) = (shell.clone(), token.to_string());
    btn.connect_clicked(move |b| {
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for op in operators() {
            menu.append(&sh.panel.button(
                &op,
                &sh.tx,
                Msg::ReplaceBlock(index, op.clone()),
            ));
        }
        menu.append(&sh.panel.button(
            "✖ 削除",
            &sh.tx,
            Msg::DeleteBlock(index),
        ));
        sh.panel.toggle(b, &menu);
    });
    btn.set_tooltip_text(Some(&format!("{tok}\nクリックで演算子を変更")));
    root.append(&btn);
    let (_, w, _, _) = root.measure(gtk::Orientation::Horizontal, -1);
    BlockView {
        root,
        indices: vec![index],
        shapes: Vec::new(),
        label_widget: None,
        icon_widget: None,
        slot: CompactSlot {
            full_width: w,
            compact_width: w,
            label_chars: 0,
            compactable: false,
            always_compact: false,
        },
    }
}

fn build_chain_block(
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    tokens: &[String],
    token_indices: &[usize],
    ends_with_tag: bool,
) -> BlockView {
    let pal = style::tag_palette();
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.add_css_class("query-block");
    root.add_css_class("query-chip");
    root.add_css_class("tag-shape-host");
    root.add_css_class("tag-chip");

    let kind = if ends_with_tag {
        TagShapeKind::ChainTag
    } else {
        TagShapeKind::ChainType
    };
    let st = pal.outline_default();
    let shape = TagShape::new(kind, 26.0);
    shape.add_css_class("tag-shape-md");
    shape.set_style(st);

    let mut children: Vec<gtk::Widget> = Vec::new();
    for (pos, &tok_idx) in token_indices.iter().enumerate() {
        let tok = &tokens[tok_idx];
        let is_last = pos + 1 == token_indices.len();
        if is_last && ends_with_tag {
            let ty_btn =
                gtk::Button::with_label(part_text(tok, BlockPart::Type));
            ty_btn.add_css_class("flat");
            ty_btn.add_css_class("tag-shape-part-btn");
            ty_btn.add_css_class("tag-shape-type");
            let (sh, comp, t) = (shell.clone(), completer.clone(), tok.clone());
            ty_btn.connect_clicked(move |b| {
                let c = panel_content(&sh, &comp, tok_idx, &t, BlockPart::Type);
                sh.panel.toggle(b, &c);
            });
            select_on_press(&ty_btn, tok_idx, shell);
            block_context_menu(&ty_btn, tok_idx, tok, shell);
            children.push(ty_btn.upcast());

            let lbl_btn =
                gtk::Button::with_label(part_text(tok, BlockPart::Label));
            lbl_btn.add_css_class("flat");
            lbl_btn.add_css_class("tag-shape-part-btn");
            lbl_btn.add_css_class("tag-shape-label");
            let (sh, comp, t) = (shell.clone(), completer.clone(), tok.clone());
            lbl_btn.connect_clicked(move |b| {
                let c =
                    panel_content(&sh, &comp, tok_idx, &t, BlockPart::Label);
                sh.panel.toggle(b, &c);
            });
            select_on_press(&lbl_btn, tok_idx, shell);
            block_context_menu(&lbl_btn, tok_idx, tok, shell);
            children.push(lbl_btn.upcast());
        } else {
            let name = tok.strip_suffix(':').unwrap_or(tok);
            let ty_btn = gtk::Button::with_label(name);
            ty_btn.add_css_class("flat");
            ty_btn.add_css_class("tag-shape-part-btn");
            ty_btn.add_css_class("tag-shape-type");
            let (sh, comp, t) = (shell.clone(), completer.clone(), tok.clone());
            ty_btn.connect_clicked(move |b| {
                let c = panel_content(&sh, &comp, tok_idx, &t, BlockPart::Type);
                sh.panel.toggle(b, &c);
            });
            select_on_press(&ty_btn, tok_idx, shell);
            block_context_menu(&ty_btn, tok_idx, tok, shell);
            children.push(ty_btn.upcast());
        }
    }
    shape.set_chain_children(children);
    root.append(&shape);
    let (_, w, _, _) = root.measure(gtk::Orientation::Horizontal, -1);
    BlockView {
        root,
        indices: token_indices.to_vec(),
        shapes: vec![(shape, st)],
        label_widget: None,
        icon_widget: None,
        slot: CompactSlot {
            full_width: w,
            compact_width: w,
            label_chars: 0,
            compactable: false,
            always_compact: false,
        },
    }
}

fn make_drop_gap(shell: &UiShell, index: usize) -> gtk::Box {
    let gap = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    gap.add_css_class("query-drop-gap");
    gap.set_valign(gtk::Align::Center);
    gap.set_visible(false);
    dnd::drop_target(&gap, &shell.tx, move || Zone::QueryInsert(index));
    gap
}

fn count_leading_groups(elem: &QueryElem) -> u8 {
    match elem {
        QueryElem::Group {
            func: QueryFunc::Paren,
            children,
            ..
        } => {
            let inner = children.first().map_or(0, count_leading_groups);
            1u8.saturating_add(inner)
        }
        QueryElem::Group { .. } => 1,
        _ => 0,
    }
}

fn count_trailing_groups(elem: &QueryElem) -> u8 {
    match elem {
        QueryElem::Group { children, .. } => {
            let inner = children.last().map_or(0, count_trailing_groups);
            1u8.saturating_add(inner)
        }
        _ => 0,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_elem_widget(
    elem: &QueryElem,
    tokens: &[String],
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    depth: u8,
    suppress_left: bool,
    suppress_right: bool,
    parent_is_group: bool,
    out: &mut BuiltQuery,
) -> gtk::Widget {
    let pal = style::tag_palette();
    match elem {
        QueryElem::Token { index } => {
            let view = build_tag_shape_block(
                shell,
                completer,
                *index,
                &tokens[*index],
            );
            let w = view.root.clone().upcast();
            out.views.push(view);
            w
        }
        QueryElem::Operator { index } => {
            let view = build_op_block(shell, *index, &tokens[*index]);
            let w = view.root.clone().upcast();
            out.views.push(view);
            w
        }
        QueryElem::Chain {
            token_indices,
            ends_with_tag,
        } => {
            let view = build_chain_block(
                shell,
                completer,
                tokens,
                token_indices,
                *ends_with_tag,
            );
            let w = view.root.clone().upcast();
            out.views.push(view);
            w
        }
        QueryElem::Group {
            open_idx,
            close_idx,
            func,
            children,
        } => {
            let is_func = *func != QueryFunc::Paren;
            let color = if is_func {
                pal.calm_teal
            } else {
                pal.nest_purple
            };
            let left_merge = if suppress_left {
                0
            } else {
                count_leading_groups(elem)
            };
            let right_merge = if suppress_right {
                0
            } else {
                count_trailing_groups(elem)
            };
            let frame = BracketFrame::new(
                BracketStyle::DottedCorners,
                color,
                parent_is_group,
                BRACKET_MIN_H,
            );
            frame.set_depth(depth.max(1));
            frame.set_edge_merges(left_merge, right_merge);
            let c_pl = if suppress_left { 0 } else { 8 };
            let c_pr = if suppress_right { 0 } else { 8 };
            frame.set_padding_h(c_pl, c_pr);

            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            row.set_valign(gtk::Align::Fill);
            if is_func {
                let open_tok = tokens[*open_idx].clone();
                let glyph = gtk::Button::with_label(func.button_label());
                glyph.add_css_class("flat");
                glyph.add_css_class("tag-nest-rail");
                glyph.set_valign(gtk::Align::Center);
                glyph.set_tooltip_text(Some(func.menu_label()));
                let (sh, comp, idx) =
                    (shell.clone(), completer.clone(), *open_idx);
                glyph.connect_clicked(move |b| {
                    let c = panel_content(
                        &sh,
                        &comp,
                        idx,
                        &open_tok,
                        BlockPart::Whole,
                    );
                    sh.panel.toggle(b, &c);
                });
                select_on_press(&glyph, *open_idx, shell);
                dnd::drop_target(&glyph, &shell.tx, move || {
                    Zone::QueryBlock(idx)
                });
                block_context_menu(
                    &glyph,
                    *open_idx,
                    &tokens[*open_idx],
                    shell,
                );
                row.append(&glyph);
            }

            for (pos, child) in children.iter().enumerate() {
                let is_first = pos == 0;
                let is_last = pos + 1 == children.len();
                let child_is_group = matches!(child, QueryElem::Group { .. });
                let child_is_plain_group = matches!(
                    child,
                    QueryElem::Group {
                        func: QueryFunc::Paren,
                        ..
                    }
                );
                let sup_l = is_first && !is_func && child_is_plain_group;
                let sup_r = is_last && child_is_group;
                let next_depth = if child_is_group {
                    depth.saturating_add(1)
                } else {
                    depth
                };
                if sup_l {
                    let gap = make_drop_gap(shell, *open_idx + 1);
                    out.gap_widgets.push(gap.clone().upcast());
                    row.append(&gap);
                }
                let widget = build_elem_widget(
                    child, tokens, shell, completer, next_depth, sup_l, sup_r,
                    true, out,
                );
                row.append(&widget);
                if sup_r {
                    let gap = make_drop_gap(shell, *close_idx);
                    out.gap_widgets.push(gap.clone().upcast());
                    row.append(&gap);
                }
            }
            if children.is_empty() {
                let gap = make_drop_gap(shell, *open_idx + 1);
                out.gap_widgets.push(gap.clone().upcast());
                row.append(&gap);
            }
            frame.set_child(Some(&row));
            out.brackets.push(BracketHandle {
                frame: frame.clone(),
                collapsed_left: left_merge,
                collapsed_right: right_merge,
                collapsed_pad_l: c_pl,
                collapsed_pad_r: c_pr,
                expanded_pad_l: 10,
                expanded_pad_r: 10,
            });
            frame.upcast()
        }
    }
}

pub(super) fn build_query_tree(
    container: &gtk::Box,
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    tokens: &[String],
) -> BuiltQuery {
    let mut out = BuiltQuery {
        views: Vec::new(),
        brackets: Vec::new(),
        gap_widgets: Vec::new(),
    };
    let elems = parse_query_tree(tokens);
    for elem in &elems {
        let widget = build_elem_widget(
            elem, tokens, shell, completer, 1, false, false, false, &mut out,
        );
        container.append(&widget);
    }
    out
}

#[cfg(test)]
pub fn block(
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
) -> BlockView {
    if is_operator(token) {
        return build_op_block(shell, index, token);
    }
    if is_paren(token) {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class("query-block");
        root.add_css_class("query-chip");
        root.add_css_class("paren-chip");
        if super::is_func_open(token) {
            root.add_css_class("func-chip");
        }
        let label_text = QueryFunc::from_open_token(token)
            .filter(|f| *f != QueryFunc::Paren)
            .map(QueryFunc::block_open_display)
            .unwrap_or(token);
        let btn = gtk::Button::with_label(label_text);
        btn.add_css_class("flat");
        let (sh, comp, tok) =
            (shell.clone(), completer.clone(), token.to_string());
        btn.connect_clicked(move |b| {
            let c = panel_content(&sh, &comp, index, &tok, BlockPart::Whole);
            sh.panel.toggle(b, &c);
        });
        select_on_press(&root, index, shell);
        dnd::drop_target(&root, &shell.tx, move || Zone::QueryBlock(index));
        block_context_menu(&root, index, token, shell);
        root.append(&btn);
        let (_, w, _, _) = root.measure(gtk::Orientation::Horizontal, -1);
        return BlockView {
            root,
            indices: vec![index],
            shapes: Vec::new(),
            label_widget: None,
            icon_widget: None,
            slot: CompactSlot {
                full_width: w,
                compact_width: w,
                label_chars: 0,
                compactable: false,
                always_compact: false,
            },
        };
    }
    build_tag_shape_block(shell, completer, index, token)
}
