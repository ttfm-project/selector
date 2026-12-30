use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use super::{
    block_has_parts, is_func_open, is_operator, is_paren, operators,
    part_candidate_query, part_text, replace_block_part, validate, BlockPart,
    QueryFunc,
};
use crate::app::Msg;
use crate::domain::identicon::{
    is_always_icon_label, parse_origin_id_label, unquote_label, CompactSlot,
};
use crate::domain::tags::parse_tag;
use crate::domain::QueryCompleter;
use crate::kit::dnd::{self, Origin, Payload, Zone};
use crate::kit::identicon::{label_identicon_widget, origin_id_widget};
use crate::kit::{clear, func_icon, func_menu_content, scrolled, UiShell};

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

fn parts(token: &str) -> Vec<(BlockPart, String)> {
    if let Some(func) = QueryFunc::from_open_token(token) {
        if func != QueryFunc::Paren {
            return vec![(
                BlockPart::Whole,
                func.block_open_display().to_string(),
            )];
        }
    }
    if is_operator(token) || is_paren(token) || !block_has_parts(token) {
        return vec![(BlockPart::Whole, token.to_string())];
    }
    let type_text = format!("{}:", part_text(token, BlockPart::Type));
    let label = part_text(token, BlockPart::Label).to_string();
    vec![(BlockPart::Type, type_text), (BlockPart::Label, label)]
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
    let err_label = gtk::Label::new(None);
    err_label.set_widget_name("block-edit-error");
    err_label.add_css_class("error");
    err_label.set_halign(gtk::Align::Start);
    err_label.set_xalign(0.0);
    err_label.set_wrap(true);
    err_label.set_max_width_chars(34);
    err_label.set_visible(false);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    fill_candidates(&list, shell, completer.as_ref(), index, token, part, "");
    let (filling, comp_c, shown, text, err_clear) = (
        shell.clone(),
        completer.clone(),
        list.clone(),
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
    content.append(&entry);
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

fn select_on_press(root: &gtk::Box, index: usize, shell: &UiShell) {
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
    root: &gtk::Box,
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
    label_widget: Option<gtk::Widget>,
    icon_widget: Option<gtk::Widget>,
    slot: CompactSlot,
}

impl BlockView {
    /// Width and label-length metrics for compaction planning.
    pub fn slot(&self) -> CompactSlot {
        self.slot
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

pub fn block(
    shell: &UiShell,
    completer: &Rc<dyn QueryCompleter>,
    index: usize,
    token: &str,
) -> BlockView {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.add_css_class("query-block");
    root.add_css_class("query-chip");
    root.add_css_class(if is_paren(token) {
        "paren-chip"
    } else if is_operator(token) {
        "op-chip"
    } else {
        "tag-chip"
    });
    if is_func_open(token) {
        root.add_css_class("func-chip");
    }
    root.set_tooltip_text(Some(&format!("{token}\nShift+クリックで範囲選択")));
    let mut label_widget: Option<gtk::Widget> = None;
    let mut icon_widget: Option<gtk::Widget> = None;
    let mut label_chars = 0usize;
    let mut always_compact = false;
    for (part, text) in parts(token) {
        let button = gtk::Button::new();
        button.add_css_class("flat");
        if part == BlockPart::Label {
            let clean = unquote_label(&text);
            label_chars = clean.chars().count();
            always_compact =
                is_always_icon_label(part_text(token, BlockPart::Type), clean);
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let lbl: gtk::Widget = if let Some((origin, offset)) =
                parse_origin_id_label(part_text(token, BlockPart::Type), clean)
            {
                origin_id_widget(origin, offset).upcast()
            } else {
                gtk::Label::new(Some(&text)).upcast()
            };
            let icon = label_identicon_widget(clean);
            icon.set_visible(false);
            content.append(&lbl);
            content.append(&icon);
            button.set_child(Some(&content));
            label_widget = Some(lbl);
            icon_widget = Some(icon.upcast());
        } else if let Some(icon) = QueryFunc::from_open_token(token)
            .filter(|_| part == BlockPart::Whole)
            .and_then(|f| func_icon(f, 13))
        {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            row.append(&icon);
            row.append(&gtk::Label::new(Some("(")));
            button.set_child(Some(&row));
        } else {
            button.set_child(Some(&gtk::Label::new(Some(&text))));
        }
        let (shell, comp, token) =
            (shell.clone(), completer.clone(), token.to_string());
        button.connect_clicked(move |button| {
            let content = panel_content(&shell, &comp, index, &token, part);
            shell.panel.toggle(button, &content);
        });
        root.append(&button);
    }
    select_on_press(&root, index, shell);
    if !is_operator(token) {
        dnd::drop_target(&root, &shell.tx, move || Zone::QueryBlock(index));
    }
    if !is_operator(token) && (!is_paren(token) || is_func_open(token)) {
        block_context_menu(&root, index, token, shell);
    }
    if let Some(payload) = payload(token, index) {
        dnd::chip_source(&root, payload, token);
    }
    let slot = if let (Some(lbl), Some(icon)) = (&label_widget, &icon_widget) {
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
    };
    BlockView {
        root,
        label_widget,
        icon_widget,
        slot,
    }
}
