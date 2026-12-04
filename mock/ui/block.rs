use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use super::dnd::{self, Origin, Payload, Zone};
use super::identicon::label_identicon_widget;
use super::{clear, scrolled, Ctx};
use crate::app::Msg;
use crate::model::identicon::{
    is_always_icon_type, unquote_label, CompactSlot,
};
use crate::model::query::{
    block_has_parts, is_operator, is_paren, operators, part_candidate_query,
    part_text, replace_block_part, validate, BlockPart,
};
use crate::model::tags::parse_tag;

fn payload(token: &str, index: usize) -> Option<Payload> {
    let origin = Origin::Block(index);
    if let Some(tag) = parse_tag(token) {
        return Some(Payload::Tag(tag, origin));
    }
    let type_name = token.strip_suffix(':')?;
    validate(token).ok()?;
    Some(Payload::Type(TagType::from(type_name), origin))
}

fn parts(token: &str) -> Vec<(BlockPart, String)> {
    if is_operator(token) || is_paren(token) || !block_has_parts(token) {
        return vec![(BlockPart::Whole, token.to_string())];
    }
    let type_text = format!("{}:", part_text(token, BlockPart::Type));
    let label = part_text(token, BlockPart::Label).to_string();
    vec![(BlockPart::Type, type_text), (BlockPart::Label, label)]
}

fn fill_candidates(
    list: &gtk::Box,
    ctx: &Ctx,
    index: usize,
    token: &str,
    part: BlockPart,
    typed: &str,
) {
    clear(list);
    let query = part_candidate_query(token, part, typed);
    let values = ctx.db.panel_candidates(&query);
    if values.is_empty() {
        list.append(&gtk::Label::new(Some("候補なし")));
    }
    for value in values {
        let next = replace_block_part(token, part, &value);
        let replace = Msg::ReplaceBlock(index, next);
        list.append(&ctx.panel.button(&value, &ctx.tx, replace));
    }
}

fn operand_panel(
    content: &gtk::Box,
    ctx: &Ctx,
    index: usize,
    token: &str,
    part: BlockPart,
) {
    let entry = gtk::Entry::new();
    entry.set_text(part_text(token, part));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    fill_candidates(&list, ctx, index, token, part, "");
    let (filling, shown, text) = (ctx.clone(), list.clone(), token.to_string());
    entry.connect_changed(move |entry| {
        let typed = entry.text();
        fill_candidates(&shown, &filling, index, &text, part, &typed);
    });
    let (committing, text) = (ctx.clone(), token.to_string());
    entry.connect_activate(move |entry| {
        committing.panel.close();
        let next = replace_block_part(&text, part, &entry.text());
        committing.tx.emit(Msg::ReplaceBlock(index, next));
    });
    content.append(&entry);
    let scroller = scrolled(&list, false);
    scroller.set_size_request(260, 170);
    content.append(&scroller);
    if let Some(tag) = parse_tag(token) {
        let staged = Payload::Tag(tag, Origin::Block(index));
        let stage = Msg::Dropped(staged, Zone::Stage);
        let button = ctx.panel.button("↓ 下ペインへ仮置き", &ctx.tx, stage);
        content.append(&button);
    }
}

fn panel_content(
    ctx: &Ctx,
    index: usize,
    token: &str,
    part: BlockPart,
) -> gtk::Box {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    if is_operator(token) {
        for operator in operators() {
            let replace = Msg::ReplaceBlock(index, operator.clone());
            content.append(&ctx.panel.button(&operator, &ctx.tx, replace));
        }
        return content;
    }
    if !is_paren(token) {
        operand_panel(&content, ctx, index, token, part);
    }
    let delete = Msg::DeleteBlock(index);
    content.append(&ctx.panel.button("✖ 削除", &ctx.tx, delete));
    content
}

fn select_on_press(root: &gtk::Box, index: usize, ctx: &Ctx) {
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let tx = ctx.tx.clone();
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

fn block_context_menu(root: &gtk::Box, index: usize, token: &str, ctx: &Ctx) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    let Ctx { panel, tx, .. } = ctx.clone();
    let anchor = root.clone();
    let copy = parse_tag(token).map(|tag| tag.to_string());
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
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

pub fn block(ctx: &Ctx, index: usize, token: &str) -> BlockView {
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
            always_compact = !clean.is_empty()
                && is_always_icon_type(part_text(token, BlockPart::Type));
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let lbl = gtk::Label::new(Some(&text));
            let icon = label_identicon_widget(clean);
            icon.set_visible(false);
            content.append(&lbl);
            content.append(&icon);
            button.set_child(Some(&content));
            label_widget = Some(lbl.upcast());
            icon_widget = Some(icon.upcast());
        } else {
            button.set_child(Some(&gtk::Label::new(Some(&text))));
        }
        let (ctx, token) = (ctx.clone(), token.to_string());
        button.connect_clicked(move |button| {
            let content = panel_content(&ctx, index, &token, part);
            ctx.panel.toggle(button, &content);
        });
        root.append(&button);
    }
    select_on_press(&root, index, ctx);
    if !is_operator(token) && !is_paren(token) {
        block_context_menu(&root, index, token, ctx);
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::{block, BlockView};
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::overlay::Panel;
    use crate::ui::style::MOCK_CSS;
    use crate::ui::Ctx;

    struct MockCss(gtk::CssProvider);

    impl MockCss {
        fn load() -> Self {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(MOCK_CSS);
            gtk::style_context_add_provider_for_display(
                &gtk::gdk::Display::default().expect("display"),
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            Self(provider)
        }
    }

    impl Drop for MockCss {
        fn drop(&mut self) {
            gtk::style_context_remove_provider_for_display(
                &gtk::gdk::Display::default().expect("display"),
                &self.0,
            );
        }
    }

    fn edge_points(
        container: &gtk::Widget,
        root: &gtk::Widget,
    ) -> [(f32, f32); 4] {
        let rect = root.compute_bounds(container).expect("bounds");
        let (x, y) = (rect.x(), rect.y());
        let (w, h) = (rect.width(), rect.height());
        [
            (x + 0.5, y + h / 2.0),
            (x + w - 0.5, y + h / 2.0),
            (x + w / 2.0, y + 0.5),
            (x + w / 2.0, y + h - 0.5),
        ]
    }

    fn part_button_at(
        container: &gtk::Widget,
        root: &gtk::Widget,
        (x, y): (f32, f32),
    ) -> Option<gtk::Widget> {
        let flags = gtk::PickFlags::DEFAULT;
        let hit = container.pick(x as f64, y as f64, flags)?;
        std::iter::successors(Some(hit), |widget| widget.parent()).find(|w| {
            w.is::<gtk::Button>() && w.parent().as_ref() == Some(root)
        })
    }

    fn run_block_edges_hit_part_buttons() {
        let _css = MockCss::load();
        let overlay = gtk::Overlay::new();
        let (tx, _rx) = relm4::channel::<Msg>();
        let ctx = Ctx {
            tx,
            db: Db::shared_samples(),
            panel: Panel::new(&overlay),
        };
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_valign(gtk::Align::Center);
        let tokens = ["status:todo", "&", "(", ")", "status:todo"];
        let views: Vec<BlockView> = tokens
            .iter()
            .enumerate()
            .map(|(index, token)| block(&ctx, index, token))
            .collect();
        for view in &views {
            row.append(&view.root);
        }
        views[4].root.add_css_class("tag-chip-error");
        overlay.set_child(Some(&row));
        let _win = crate::test_window(600, 120, &overlay);
        crate::pump_until(Duration::from_millis(200), || {
            views.iter().all(|view| view.root.width() > 0)
        });

        let container = overlay.upcast_ref::<gtk::Widget>();
        for (token, view) in tokens.iter().zip(&views) {
            let root = view.root.upcast_ref::<gtk::Widget>();
            for point in edge_points(container, root) {
                let part = part_button_at(container, root, point);
                assert!(part.is_some(), "{token} {point:?} misses a part");
            }
        }
    }

    #[test]
    fn block_edges_hit_part_buttons() {
        crate::on_gtk_thread(run_block_edges_hit_part_buttons);
    }
}
