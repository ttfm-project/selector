use std::cell::{Cell, RefCell};
use std::rc::Rc;

use emojis::Group;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::gtk_ext::scrolled;
use super::super::{Tx, UiShell};
use super::{choose_symbol, IconTarget};

pub struct EmojiGroupSpec {
    pub group: Option<Group>,
    pub name: &'static str,
    pub label: &'static str,
    pub tooltip: &'static str,
}

const fn group_spec(
    group: Option<Group>,
    name: &'static str,
    label: &'static str,
    tooltip: &'static str,
) -> EmojiGroupSpec {
    EmojiGroupSpec {
        group,
        name,
        label,
        tooltip,
    }
}

pub const EMOJI_GROUPS: &[EmojiGroupSpec] = &[
    group_spec(None, "emoji-group-all", "全", "すべて"),
    group_spec(
        Some(Group::SmileysAndEmotion),
        "emoji-group-smileys",
        "😀",
        "スマイリーと感情",
    ),
    group_spec(
        Some(Group::PeopleAndBody),
        "emoji-group-people",
        "👋",
        "人と体",
    ),
    group_spec(
        Some(Group::AnimalsAndNature),
        "emoji-group-animals",
        "🐾",
        "動物と自然",
    ),
    group_spec(
        Some(Group::FoodAndDrink),
        "emoji-group-food",
        "🍎",
        "食べ物と飲み物",
    ),
    group_spec(
        Some(Group::TravelAndPlaces),
        "emoji-group-travel",
        "🚀",
        "旅行と場所",
    ),
    group_spec(
        Some(Group::Activities),
        "emoji-group-activities",
        "⚽",
        "活動",
    ),
    group_spec(Some(Group::Objects), "emoji-group-objects", "💡", "物"),
    group_spec(Some(Group::Symbols), "emoji-group-symbols", "⭐", "記号"),
    group_spec(Some(Group::Flags), "emoji-group-flags", "🏁", "旗"),
];

pub fn collect_emojis() -> Vec<&'static emojis::Emoji> {
    emojis::iter().collect()
}

pub fn emoji_matches(
    emoji: &emojis::Emoji,
    needle: &str,
    group: Option<Group>,
) -> bool {
    if group.is_some_and(|wanted| emoji.group() != wanted) {
        return false;
    }
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    let name_hit = emoji.name().to_lowercase().contains(&needle);
    if emoji.as_str() == needle || name_hit {
        return true;
    }
    let code = needle.trim_matches(':');
    !code.is_empty() && emoji.shortcodes().any(|sc| sc.contains(code))
}

pub fn emoji_tooltip(emoji: &emojis::Emoji) -> String {
    match emoji.shortcode() {
        Some(code) => format!("{} (:{code}:)", emoji.name()),
        None => emoji.name().to_string(),
    }
}

fn setup_emoji_item(_: &gtk::SignalListItemFactory, obj: &glib::Object) {
    let Some(item) = obj.downcast_ref::<gtk::ListItem>() else {
        return;
    };
    let label = gtk::Label::new(None);
    label.add_css_class("icon-picker-emoji");
    label.set_halign(gtk::Align::Center);
    label.set_valign(gtk::Align::Center);
    label.set_size_request(28, 28);
    label.set_margin_top(2);
    label.set_margin_bottom(2);
    label.set_margin_start(2);
    label.set_margin_end(2);
    item.set_child(Some(&label));
}

fn bind_emoji_item(_: &gtk::SignalListItemFactory, obj: &glib::Object) {
    let Some(item) = obj.downcast_ref::<gtk::ListItem>() else {
        return;
    };
    let Some(text) = item.item().and_downcast::<gtk::StringObject>() else {
        return;
    };
    let Some(label) = item.child().and_downcast::<gtk::Label>() else {
        return;
    };
    let text = text.string();
    label.set_text(text.as_str());
    let tip = emojis::get(text.as_str()).map(emoji_tooltip);
    label.set_tooltip_text(tip.as_deref());
}

fn build_emoji_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(setup_emoji_item);
    factory.connect_bind(bind_emoji_item);
    factory
}

fn emoji_obj_matches(
    obj: &glib::Object,
    wanted: &RefCell<String>,
    selected: &Cell<Option<Group>>,
) -> bool {
    let Some(item) = obj.downcast_ref::<gtk::StringObject>() else {
        return false;
    };
    let text = item.string();
    let Some(emoji) = emojis::get(text.as_str()) else {
        return false;
    };
    emoji_matches(emoji, &wanted.borrow(), selected.get())
}

fn filtered_emoji_model(
    wanted: Rc<RefCell<String>>,
) -> (
    gtk::FilterListModel,
    Rc<Cell<Option<Group>>>,
    gtk::CustomFilter,
) {
    let all = collect_emojis();
    let refs: Vec<&str> = all.iter().map(|emoji| emoji.as_str()).collect();
    let store = gtk::StringList::new(&refs);
    let group = Rc::new(Cell::new(None));
    let selected = group.clone();
    let custom = gtk::CustomFilter::new(move |obj| {
        emoji_obj_matches(obj, &wanted, &selected)
    });
    let filtered = gtk::FilterListModel::new(Some(store), Some(custom.clone()));
    (filtered, group, custom)
}

fn activate_emoji(
    panel: &super::super::overlay::Panel,
    tx: &Tx,
    target: &IconTarget,
    model: &gtk::FilterListModel,
    pos: u32,
) {
    let Some(obj) = model.item(pos).and_downcast::<gtk::StringObject>() else {
        return;
    };
    choose_symbol(panel, tx, target, obj.string().as_str());
}

fn emoji_grid(
    shell: &UiShell,
    target: &IconTarget,
    filtered: &gtk::FilterListModel,
) -> gtk::GridView {
    let selection = gtk::NoSelection::new(Some(filtered.clone()));
    let factory = build_emoji_factory();
    let grid = gtk::GridView::new(Some(selection), Some(factory));
    grid.set_widget_name("emoji-grid");
    grid.add_css_class("icon-picker-grid");
    grid.set_min_columns(8);
    grid.set_max_columns(8);
    grid.set_single_click_activate(true);
    let (panel, tx, model) =
        (shell.panel.clone(), shell.tx.clone(), filtered.clone());
    let target = target.clone();
    grid.connect_activate(move |_, pos| {
        activate_emoji(&panel, &tx, &target, &model, pos)
    });
    grid
}

fn connect_group_button(
    button: &gtk::ToggleButton,
    target: Option<Group>,
    group: &Rc<Cell<Option<Group>>>,
    custom: &gtk::CustomFilter,
    scroller: &gtk::ScrolledWindow,
) {
    let (group, custom, scroller) =
        (group.clone(), custom.clone(), scroller.clone());
    button.connect_toggled(move |toggle| {
        if !toggle.is_active() {
            return;
        }
        group.set(target);
        custom.changed(gtk::FilterChange::Different);
        scroller.vadjustment().set_value(0.0);
    });
}

fn group_button(
    spec: &EmojiGroupSpec,
    radio: Option<&gtk::ToggleButton>,
) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::with_label(spec.label);
    button.add_css_class("icon-picker-group");
    button.set_widget_name(spec.name);
    button.set_tooltip_text(Some(spec.tooltip));
    button.set_hexpand(true);
    button.set_focus_on_click(false);
    button.set_group(radio);
    button.set_active(spec.group.is_none());
    button
}

fn emoji_group_bar(
    group: Rc<Cell<Option<Group>>>,
    custom: gtk::CustomFilter,
    scroller: gtk::ScrolledWindow,
) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    bar.set_widget_name("emoji-groups");
    let mut radio: Option<gtk::ToggleButton> = None;
    for spec in EMOJI_GROUPS {
        let button = group_button(spec, radio.as_ref());
        radio.get_or_insert_with(|| button.clone());
        connect_group_button(&button, spec.group, &group, &custom, &scroller);
        bar.append(&button);
    }
    bar
}

pub(super) fn emoji_page(
    shell: &UiShell,
    target: &IconTarget,
    wanted: Rc<RefCell<String>>,
) -> (gtk::Box, gtk::CustomFilter) {
    let (filtered, group, custom) = filtered_emoji_model(wanted);
    let grid = emoji_grid(shell, target, &filtered);
    let scroller = scrolled(&grid, false);
    scroller.set_vexpand(true);
    let groups = emoji_group_bar(group, custom.clone(), scroller.clone());
    let page = gtk::Box::new(gtk::Orientation::Vertical, 4);
    page.append(&groups);
    page.append(&scroller);
    (page, custom)
}
