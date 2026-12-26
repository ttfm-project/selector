use std::cell::{Cell, RefCell};
use std::rc::Rc;

use emojis::Group;
use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::identicon::{identicon_widget, IDENTICON_SIZE};
use super::overlay::Panel;
use super::{scrolled, Ctx, Tx};
use crate::app::{LeftPaneMsg, Msg};
use crate::model::favorites::DEFAULT_PIN_SET_ICON;
use crate::model::identicon::Identicon;
use crate::model::view_prefs::DefaultItemKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconTarget {
    Query(String),
    PinSet(usize),
    DefaultItem(DefaultItemKind),
}

impl IconTarget {
    pub fn set_theme_msg(&self, icon: Option<String>) -> Msg {
        match self {
            Self::Query(query) => {
                Msg::LeftPane(LeftPaneMsg::SetQueryIcon(query.clone(), icon))
            }
            Self::PinSet(index) => {
                Msg::LeftPane(LeftPaneMsg::SetPinSetIcon(*index, icon))
            }
            Self::DefaultItem(kind) => Msg::SetDefaultItemIcon(*kind, icon),
        }
    }

    pub fn set_symbol_msg(&self, raw: String) -> Msg {
        match self {
            Self::Query(query) => {
                Msg::LeftPane(LeftPaneMsg::SetQuerySymbol(query.clone(), raw))
            }
            Self::PinSet(index) => {
                Msg::LeftPane(LeftPaneMsg::SetPinSetSymbol(*index, raw))
            }
            Self::DefaultItem(kind) => Msg::SetDefaultItemSymbol(*kind, raw),
        }
    }
}

const SYMBOLIC: &str = "-symbolic";
const THEME_PAGE: &str = "theme";
const EMOJI_PAGE: &str = "emoji";
const THEME_HINT: &str = "アイコン名で絞り込み";
const EMOJI_HINT: &str = "絵文字を英語名で絞り込み";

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

const EMOJI_GROUPS: &[EmojiGroupSpec] = &[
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

pub fn collect_symbolic_icons(display: &gdk::Display) -> Vec<String> {
    let theme = gtk::IconTheme::for_display(display);
    let mut names: Vec<String> = theme
        .icon_names()
        .iter()
        .map(|name| name.to_string())
        .filter(|name| name.ends_with(SYMBOLIC))
        .collect();
    names.sort();
    names.dedup();
    names
}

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

fn build_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, obj| {
        let Some(item) = obj.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let image = gtk::Image::new();
        image.set_pixel_size(20);
        image.set_margin_top(4);
        image.set_margin_bottom(4);
        image.set_margin_start(4);
        image.set_margin_end(4);
        item.set_child(Some(&image));
    });
    factory.connect_bind(|_, obj| {
        let Some(item) = obj.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(name) = item.item().and_downcast::<gtk::StringObject>() else {
            return;
        };
        let Some(image) = item.child().and_downcast::<gtk::Image>() else {
            return;
        };
        let text = name.string();
        image.set_icon_name(Some(text.as_str()));
        image.set_tooltip_text(Some(text.as_str()));
    });
    factory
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

fn theme_obj_matches(obj: &glib::Object, wanted: &RefCell<String>) -> bool {
    let Some(item) = obj.downcast_ref::<gtk::StringObject>() else {
        return false;
    };
    let text = wanted.borrow();
    text.is_empty() || item.string().to_lowercase().contains(text.as_str())
}

fn filtered_model(
    icons: &[String],
    wanted: Rc<RefCell<String>>,
) -> (gtk::FilterListModel, gtk::CustomFilter) {
    let refs: Vec<&str> = icons.iter().map(String::as_str).collect();
    let store = gtk::StringList::new(&refs);
    let custom =
        gtk::CustomFilter::new(move |obj| theme_obj_matches(obj, &wanted));
    let filtered = gtk::FilterListModel::new(Some(store), Some(custom.clone()));
    (filtered, custom)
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

fn icon_grid(
    ctx: &Ctx,
    target: &IconTarget,
    filtered: &gtk::FilterListModel,
) -> gtk::GridView {
    let selection = gtk::NoSelection::new(Some(filtered.clone()));
    let grid = gtk::GridView::new(Some(selection), Some(build_factory()));
    grid.set_widget_name("icon-grid");
    grid.add_css_class("icon-picker-grid");
    grid.set_min_columns(8);
    grid.set_max_columns(8);
    grid.set_single_click_activate(true);
    let (panel, tx, model) =
        (ctx.panel.clone(), ctx.tx.clone(), filtered.clone());
    let target = target.clone();
    grid.connect_activate(move |_, pos| {
        let Some(obj) = model.item(pos).and_downcast::<gtk::StringObject>()
        else {
            return;
        };
        panel.close();
        let chosen = Some(obj.string().to_string());
        tx.emit(target.set_theme_msg(chosen));
    });
    grid
}

fn activate_emoji(
    panel: &Panel,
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
    ctx: &Ctx,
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
        (ctx.panel.clone(), ctx.tx.clone(), filtered.clone());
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

fn emoji_page(
    ctx: &Ctx,
    target: &IconTarget,
    wanted: Rc<RefCell<String>>,
) -> (gtk::Box, gtk::CustomFilter) {
    let (filtered, group, custom) = filtered_emoji_model(wanted);
    let grid = emoji_grid(ctx, target, &filtered);
    let scroller = scrolled(&grid, false);
    scroller.set_vexpand(true);
    let groups = emoji_group_bar(group, custom.clone(), scroller.clone());
    let page = gtk::Box::new(gtk::Orientation::Vertical, 4);
    page.append(&groups);
    page.append(&scroller);
    (page, custom)
}

fn tab_button(
    label: &str,
    name: &str,
    radio: Option<&gtk::ToggleButton>,
    active: bool,
) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::with_label(label);
    button.set_widget_name(name);
    button.set_focus_on_click(false);
    button.set_group(radio);
    button.set_active(active);
    button
}

fn connect_tab(
    button: &gtk::ToggleButton,
    stack: &gtk::Stack,
    filter: &gtk::Entry,
    page: &'static str,
    hint: &'static str,
) {
    let (stack, filter) = (stack.clone(), filter.clone());
    button.connect_toggled(move |toggle| {
        if !toggle.is_active() {
            return;
        }
        stack.set_visible_child_name(page);
        filter.set_placeholder_text(Some(hint));
        filter.grab_focus();
    });
}

fn mode_tabs(stack: &gtk::Stack, filter: &gtk::Entry) -> gtk::Box {
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tabs.add_css_class("linked");
    let theme = tab_button("アイコン", "icon-tab-theme", None, true);
    let emoji = tab_button("絵文字", "icon-tab-emoji", Some(&theme), false);
    connect_tab(&theme, stack, filter, THEME_PAGE, THEME_HINT);
    connect_tab(&emoji, stack, filter, EMOJI_PAGE, EMOJI_HINT);
    tabs.append(&theme);
    tabs.append(&emoji);
    tabs
}

fn filter_entry(
    wanted: Rc<RefCell<String>>,
    theme_filter: gtk::CustomFilter,
    emoji_filter: gtk::CustomFilter,
) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_widget_name("icon-filter");
    entry.set_placeholder_text(Some(THEME_HINT));
    entry.connect_changed(move |entry| {
        *wanted.borrow_mut() = entry.text().trim().to_lowercase();
        theme_filter.changed(gtk::FilterChange::Different);
        emoji_filter.changed(gtk::FilterChange::Different);
    });
    entry
}

fn choose_symbol(panel: &Panel, tx: &Tx, target: &IconTarget, text: &str) {
    panel.close();
    tx.emit(target.set_symbol_msg(text.to_string()));
}

fn symbol_entry(
    ctx: &Ctx,
    target: &IconTarget,
    current: Option<&str>,
) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_widget_name("icon-symbol");
    entry.set_placeholder_text(Some("任意の文字1つ (Enter で設定)"));
    entry.set_text(current.unwrap_or_default());
    let (panel, tx, target) =
        (ctx.panel.clone(), ctx.tx.clone(), target.clone());
    let chosen = move |entry: &gtk::Entry| {
        choose_symbol(&panel, &tx, &target, &entry.text())
    };
    entry.connect_activate(chosen);
    entry
}

fn default_icon_button(ctx: &Ctx, target: &IconTarget) -> gtk::Button {
    let unset = target.set_theme_msg(None);
    let button = ctx.panel.button("", &ctx.tx, unset);
    button.set_widget_name("icon-default");
    button.set_halign(gtk::Align::Start);
    let (preview, text, tip) = match target {
        IconTarget::Query(query) => {
            let icon = Identicon::for_query(query);
            let widget: gtk::Widget =
                identicon_widget(icon, IDENTICON_SIZE).upcast();
            (widget, "自動生成", "アイコンを設定しない (自動生成)")
        }
        IconTarget::PinSet(_) => {
            let image = gtk::Image::from_icon_name(DEFAULT_PIN_SET_ICON);
            image.set_pixel_size(IDENTICON_SIZE);
            (image.upcast(), "既定", "既定のアイコンに戻す")
        }
        IconTarget::DefaultItem(kind) => {
            let image = gtk::Image::from_icon_name(kind.builtin_icon_name());
            image.set_pixel_size(IDENTICON_SIZE);
            (image.upcast(), "既定", "既定のアイコンに戻す")
        }
    };
    button.set_tooltip_text(Some(tip));
    let label = gtk::Label::new(Some(text));
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    content.append(&preview);
    content.append(&label);
    button.set_child(Some(&content));
    button
}

pub fn picker_parts_for(
    ctx: &Ctx,
    target: &IconTarget,
    current_symbol: Option<&str>,
    icons: &[String],
) -> (gtk::Box, gtk::Entry) {
    let wanted = Rc::new(RefCell::new(String::new()));
    let reset = default_icon_button(ctx, target);
    reset.set_hexpand(true);
    let (filtered, theme_filter) = filtered_model(icons, wanted.clone());
    let grid = icon_grid(ctx, target, &filtered);
    let theme_scroller = scrolled(&grid, false);
    theme_scroller.set_vexpand(true);
    let (emoji_box, emoji_filter) = emoji_page(ctx, target, wanted.clone());
    let stack = gtk::Stack::new();
    stack.set_widget_name("icon-stack");
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_size_request(340, 240);
    stack.add_named(&theme_scroller, Some(THEME_PAGE));
    stack.add_named(&emoji_box, Some(EMOJI_PAGE));
    stack.set_visible_child_name(THEME_PAGE);
    let filter = filter_entry(wanted, theme_filter, emoji_filter);
    let tabs = mode_tabs(&stack, &filter);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    header.append(&reset);
    header.append(&tabs);
    let symbol = symbol_entry(ctx, target, current_symbol);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&header);
    content.append(&filter);
    content.append(&stack);
    content.append(&symbol);
    (content, filter)
}

#[cfg(test)]
pub fn picker_parts(
    ctx: &Ctx,
    query: &str,
    current_symbol: Option<&str>,
    icons: &[String],
) -> (gtk::Box, gtk::Entry) {
    let target = IconTarget::Query(query.to_string());
    picker_parts_for(ctx, &target, current_symbol, icons)
}

pub fn open_icon_picker_for(
    ctx: &Ctx,
    anchor: &impl IsA<gtk::Widget>,
    target: &IconTarget,
    current_symbol: Option<&str>,
) {
    let icons = collect_symbolic_icons(&anchor.display());
    let (content, filter) =
        picker_parts_for(ctx, target, current_symbol, &icons);
    let right = f64::from(anchor.width());
    ctx.panel.open(anchor, right, 0.0, &content);
    filter.grab_focus();
}

pub fn open_icon_picker(
    ctx: &Ctx,
    anchor: &impl IsA<gtk::Widget>,
    query: &str,
    current_symbol: Option<&str>,
) {
    let target = IconTarget::Query(query.to_string());
    open_icon_picker_for(ctx, anchor, &target, current_symbol);
}

#[cfg(test)]
mod tests {
    use super::{
        collect_emojis, emoji_matches, emoji_tooltip, IconTarget, EMOJI_GROUPS,
    };
    use crate::app::{LeftPaneMsg, Msg};

    #[test]
    fn icon_target_maps_theme_and_symbol_messages() {
        let query = IconTarget::Query("status:todo".to_string());
        assert!(matches!(
            query.set_theme_msg(Some("folder-symbolic".into())),
            Msg::LeftPane(LeftPaneMsg::SetQueryIcon(q, Some(i)))
                if q == "status:todo" && i == "folder-symbolic"
        ));
        assert!(matches!(
            query.set_theme_msg(None),
            Msg::LeftPane(LeftPaneMsg::SetQueryIcon(q, None))
                if q == "status:todo"
        ));
        assert!(matches!(
            query.set_symbol_msg("♪".into()),
            Msg::LeftPane(LeftPaneMsg::SetQuerySymbol(q, s))
                if q == "status:todo" && s == "♪"
        ));

        let pin_set = IconTarget::PinSet(2);
        assert!(matches!(
            pin_set.set_theme_msg(Some("folder-symbolic".into())),
            Msg::LeftPane(LeftPaneMsg::SetPinSetIcon(2, Some(i)))
                if i == "folder-symbolic"
        ));
        assert!(matches!(
            pin_set.set_theme_msg(None),
            Msg::LeftPane(LeftPaneMsg::SetPinSetIcon(2, None))
        ));
        assert!(matches!(
            pin_set.set_symbol_msg("🔥".into()),
            Msg::LeftPane(LeftPaneMsg::SetPinSetSymbol(2, s)) if s == "🔥"
        ));

        let default_item = IconTarget::DefaultItem(
            crate::model::view_prefs::DefaultItemKind::Folder,
        );
        assert!(matches!(
            default_item.set_theme_msg(Some("folder-open-symbolic".into())),
            Msg::SetDefaultItemIcon(
                crate::model::view_prefs::DefaultItemKind::Folder,
                Some(i)
            ) if i == "folder-open-symbolic"
        ));
        assert!(matches!(
            default_item.set_theme_msg(None),
            Msg::SetDefaultItemIcon(
                crate::model::view_prefs::DefaultItemKind::Folder,
                None
            )
        ));
        assert!(matches!(
            default_item.set_symbol_msg("📁".into()),
            Msg::SetDefaultItemSymbol(
                crate::model::view_prefs::DefaultItemKind::Folder,
                s
            ) if s == "📁"
        ));
    }

    #[test]
    fn emoji_groups_cover_all_categories_without_duplicates() {
        assert_eq!(EMOJI_GROUPS.len(), 10);
        assert!(EMOJI_GROUPS[0].group.is_none());
        let listed: Vec<emojis::Group> =
            EMOJI_GROUPS.iter().filter_map(|spec| spec.group).collect();
        let expected: Vec<emojis::Group> = emojis::Group::iter().collect();
        assert_eq!(listed, expected);
    }

    fn has_emoji(all: &[&emojis::Emoji], text: &str) -> bool {
        all.iter().any(|emoji| emoji.as_str() == text)
    }

    fn roundtrips_get(emoji: &&emojis::Emoji) -> bool {
        emojis::get(emoji.as_str()) == Some(*emoji)
    }

    #[test]
    fn collect_emojis_returns_all_entries_and_roundtrips_via_get() {
        let all = collect_emojis();
        assert!(!all.is_empty());
        assert!(has_emoji(&all, "🚀"));
        assert!(has_emoji(&all, "📁"));
        assert!(all.iter().all(roundtrips_get));
    }

    #[test]
    fn emoji_matches_checks_group_name_shortcode_and_glyph() {
        let rocket = emojis::get("🚀").unwrap();
        let thumbs = emojis::get("👍").unwrap();
        let travel = Some(emojis::Group::TravelAndPlaces);
        let food = Some(emojis::Group::FoodAndDrink);
        assert!(emoji_matches(rocket, "", None));
        assert!(emoji_matches(rocket, "   ", travel));
        assert!(!emoji_matches(rocket, "", food));
        assert!(emoji_matches(rocket, "ROCK", travel));
        assert!(emoji_matches(rocket, ":rocket:", None));
        assert!(emoji_matches(rocket, "rocket", None));
        assert!(emoji_matches(rocket, "🚀", travel));
        assert!(emoji_matches(thumbs, "+1", None));
        assert!(!emoji_matches(rocket, "banana", None));
        assert!(!emoji_matches(rocket, "::", None));
    }

    fn no_shortcode(emoji: &&emojis::Emoji) -> bool {
        emoji.shortcode().is_none()
    }

    #[test]
    fn emoji_tooltip_formats_name_and_optional_shortcode() {
        let rocket = emojis::get("🚀").unwrap();
        assert_eq!(emoji_tooltip(rocket), "rocket (:rocket:)");
        let plain = emojis::iter().find(no_shortcode).unwrap();
        assert_eq!(emoji_tooltip(plain), plain.name());
    }
}
