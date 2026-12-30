use ttfm::db::BiticalType;
use ttfm::edit::EditStrategy;
use ttfm::types::{ItemId, Origin, SType};
use ttfm::{Item, ItemKind, TagType, TypedTag};

use crate::domain::identicon::origin_icon_name;
#[cfg(test)]
pub use crate::domain::tags::resolve_type_properties;
pub use crate::domain::tags::TypeProperties;
use crate::domain::tags::{
    definition_key, effective_def_kind, escape_ttql_quoted, id_query, is_dir,
    is_meta_wildcard_tag, item_path, parse_tag_title,
    registerable_volatile_def, tag_definition_query, tag_text,
    type_definition_query, DefItemKind, VolatileDefTarget,
};

pub const FOCUS_ID_TOOLTIP_MAX: usize = 20;
pub const FOCUS_MEDIUM_BASE_WIDTH: i32 = 500;
pub const FOCUS_MEDIUM_BASE_HEIGHT: i32 = 440;
pub const FOCUS_COMPACT_BASE_WIDTH: i32 = 400;
pub const FOCUS_MEDIUM_WIDTH_RATIO: f64 = 0.54;
pub const FOCUS_MEDIUM_HEIGHT_RATIO: f64 = 0.72;
pub const FOCUS_CARD_FRAME_MARGIN: i32 = 16;

/// Compute a single axis size scaled by `ratio`, floored at `base`,
/// and shrunk inside `pane - margin * 2` when the pane hits the frame.
pub fn focus_responsive_axis(
    pane: i32,
    base: i32,
    ratio: f64,
    margin: i32,
) -> i32 {
    if pane <= 0 {
        return base;
    }
    let avail = (pane - margin * 2).max(1);
    let scaled = (pane as f64 * ratio).round() as i32;
    scaled.max(base).min(avail)
}

/// Compute the target `(width, height)` for the medium preview focus card.
pub fn focus_medium_card_size(pane_w: i32, pane_h: i32) -> (i32, i32) {
    (
        focus_responsive_axis(
            pane_w,
            FOCUS_MEDIUM_BASE_WIDTH,
            FOCUS_MEDIUM_WIDTH_RATIO,
            FOCUS_CARD_FRAME_MARGIN,
        ),
        focus_responsive_axis(
            pane_h,
            FOCUS_MEDIUM_BASE_HEIGHT,
            FOCUS_MEDIUM_HEIGHT_RATIO,
            FOCUS_CARD_FRAME_MARGIN,
        ),
    )
}

/// Compute the allocated width for a compact focus card inside `pane_w`.
pub fn focus_compact_card_width(pane_w: i32, nat_w: i32) -> i32 {
    if pane_w <= 0 {
        return nat_w.max(FOCUS_COMPACT_BASE_WIDTH);
    }
    let avail = (pane_w - FOCUS_CARD_FRAME_MARGIN * 2).max(1);
    nat_w.max(FOCUS_COMPACT_BASE_WIDTH).min(avail)
}

pub const FOCUS_TOOLBAR_MIN_CARD_WIDTH: i32 = 440;
pub const FOCUS_NAV_MIN_CARD_WIDTH: i32 = 320;

/// Return `(show_toolbar, show_nav)` for a focus card of width `card_w`.
pub fn focus_top_bar_visibility(card_w: i32) -> (bool, bool) {
    (
        card_w >= FOCUS_TOOLBAR_MIN_CARD_WIDTH,
        card_w >= FOCUS_NAV_MIN_CARD_WIDTH,
    )
}

/// Return available inner width for the focus card action row.
pub fn focus_actions_avail_width(card_w: i32, pad: i32) -> i32 {
    (card_w - pad).max(120)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardIdIcon {
    Theme(&'static str),
    Resource(&'static str),
}

/// Extract `(Origin, local_offset)` when `id` is a stored `ItemId`.
pub fn stored_origin_offset(id: ItemId) -> Option<(Origin, i64)> {
    let ItemId::Stored(raw) = id else {
        return None;
    };
    let origin = Origin::within(raw);
    Some((origin, raw - origin.block_lo()))
}

/// Select the icon shown on an item/focus card ID tab.
pub fn card_id_icon(item: &Item, origin: Option<Origin>) -> CardIdIcon {
    match effective_def_kind(item) {
        Some(DefItemKind::Tag) => CardIdIcon::Resource("typedtag-symbolic.svg"),
        Some(DefItemKind::Type) => {
            CardIdIcon::Resource("typedtag-type-symbolic.svg")
        }
        None if item.item_kind == ItemKind::File && is_dir(item) => {
            CardIdIcon::Theme("folder-symbolic")
        }
        None if item.item_kind == ItemKind::Volatile => {
            CardIdIcon::Theme("text-x-generic-symbolic")
        }
        None => {
            let name = origin
                .map(origin_icon_name)
                .unwrap_or("text-x-generic-symbolic");
            CardIdIcon::Theme(name)
        }
    }
}

/// Return the CSS modifier class styling the numeric ID offset for `origin`.
pub fn origin_id_num_css_class(origin: Origin) -> Option<&'static str> {
    match origin {
        Origin::File => None,
        Origin::User => Some("origin-id-num-user"),
        Origin::Plugin => Some("origin-id-num-plugin"),
        Origin::Builtin => Some("origin-id-num-builtin"),
    }
}

/// Format stored item IDs as newline-separated `item_id:...` query tags.
pub fn format_item_id_copy_text(items: &[Item]) -> Option<String> {
    let lines: Vec<String> = items
        .iter()
        .filter(|item| item.id.is_stored())
        .map(|item| format!("item_id:{}", item.id))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Format item IDs for a card ID tab tooltip (up to 20 stored items).
pub fn format_item_id_tooltip(items: &[Item]) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    let ids: Vec<String> = items
        .iter()
        .filter(|item| item.id.is_stored())
        .map(|item| item.id.to_string())
        .collect();
    match ids.as_slice() {
        [] => {
            if items.len() == 1 {
                Some("未登録（ID なし）".to_string())
            } else {
                Some(format!("{} 件（未登録・ID なし）", items.len()))
            }
        }
        [only] => Some(only.clone()),
        many => {
            let total = many.len();
            let mut lines =
                Vec::with_capacity(total.min(FOCUS_ID_TOOLTIP_MAX) + 2);
            lines.push(format!("{total} 件"));
            for id in many.iter().take(FOCUS_ID_TOOLTIP_MAX) {
                lines.push(id.clone());
            }
            if total > FOCUS_ID_TOOLTIP_MAX {
                lines.push(format!(
                    "... 他 {} 件",
                    total - FOCUS_ID_TOOLTIP_MAX
                ));
            }
            Some(lines.join("\n"))
        }
    }
}

pub fn strategy_label(strategy: Option<EditStrategy>) -> &'static str {
    match strategy {
        Some(EditStrategy::Append) => "Append",
        Some(EditStrategy::Replace) => "Replace",
        Some(EditStrategy::RemoveOnly) => "削除のみ",
        Some(EditStrategy::Relocate) => "Relocate",
        Some(EditStrategy::SetFileAttr) => "属性更新",
        Some(EditStrategy::ModifyInjection) => "自動注入",
        None => "編集不可",
    }
}

pub fn data_type_label(data_type: BiticalType) -> &'static str {
    match data_type {
        BiticalType::String => "string",
        BiticalType::Integer => "integer",
        BiticalType::Double => "double",
        BiticalType::Boolean => "boolean",
        BiticalType::Uuid => "uuid",
    }
}

/// Return the associated `TagType` only for `Type` or `Tag` definition items.
pub fn focus_type_for_definition(item: &Item) -> Option<TagType> {
    match effective_def_kind(item)? {
        DefItemKind::Type => Some(TagType::from(definition_key(item))),
        DefItemKind::Tag => parse_tag_title(&definition_key(item))
            .filter(|tag| !is_meta_wildcard_tag(tag))
            .map(|tag| tag.tag_type()),
    }
}

/// Format concise property badge labels for a Type/Tag definition focus card.
pub fn type_property_badges(props: &TypeProperties) -> Vec<String> {
    let kind = if props.is_builtin {
        "組み込み"
    } else {
        "ユーザー定義"
    };
    let mut badges = vec![
        format!("戦略: {}", strategy_label(props.strategy)),
        format!("区分: {kind}"),
    ];
    if let Some(data_type) = props.data_type {
        badges.push(format!("型: {}", data_type_label(data_type)));
    }
    badges
}

#[derive(Clone, Debug, PartialEq)]
pub enum FocusAction {
    RegisterDef(VolatileDefTarget),
    QueryReplace(String),
    QueryAppend(String),
    ShowAsItem(String),
    OpenExternal,
    Delete,
}

/// Format multiple tags as an OR query selecting their Tag definition items.
pub fn tags_definition_query(tags: &[TypedTag]) -> Option<String> {
    let parts: Vec<String> = tags
        .iter()
        .filter(|tag| !is_meta_wildcard_tag(tag))
        .map(tag_definition_query)
        .collect();
    (!parts.is_empty()).then(|| parts.join(" | "))
}

/// Format multiple Types as an OR query selecting their Type definition items.
pub fn types_definition_query(types: &[TagType]) -> Option<String> {
    let parts: Vec<String> = types.iter().map(type_definition_query).collect();
    (!parts.is_empty()).then(|| parts.join(" | "))
}

fn definition_query_for_item(item: &Item) -> Option<String> {
    match effective_def_kind(item)? {
        DefItemKind::Tag => parse_tag_title(&definition_key(item))
            .filter(|tag| !is_meta_wildcard_tag(tag))
            .map(|t| tag_definition_query(&t)),
        DefItemKind::Type => {
            Some(type_definition_query(&TagType::from(definition_key(item))))
        }
    }
}

pub fn focus_query_operand(item: &Item) -> Option<String> {
    match effective_def_kind(item) {
        Some(DefItemKind::Tag) => parse_tag_title(&definition_key(item))
            .map(|tag| tag_text(&tag))
            .or_else(|| Some(definition_key(item))),
        Some(DefItemKind::Type) => Some(format!("{}:*", definition_key(item))),
        None if item.item_kind == ItemKind::File && is_dir(item) => {
            let path = item_path(item)?;
            let escaped = escape_ttql_quoted(&path.display().to_string(), true);
            Some(format!("parentdir:\"{escaped}\""))
        }
        None => None,
    }
}

fn stack_query_actions(
    items: &[Item],
    expected: DefItemKind,
) -> Option<Vec<FocusAction>> {
    if items.len() < 2
        || !items
            .iter()
            .all(|item| effective_def_kind(item) == Some(expected))
    {
        return None;
    }
    let operands: Vec<String> =
        items.iter().filter_map(focus_query_operand).collect();
    if operands.is_empty() {
        return None;
    }
    let query = operands.join(" | ");
    let mut actions = vec![
        FocusAction::QueryReplace(query.clone()),
        FocusAction::QueryAppend(query),
    ];
    let defs: Vec<String> =
        items.iter().filter_map(definition_query_for_item).collect();
    if !defs.is_empty() {
        actions.push(FocusAction::ShowAsItem(defs.join(" | ")));
    }
    Some(actions)
}

fn item_stack_query(items: &[Item]) -> Option<String> {
    let ids: Vec<ItemId> = items
        .iter()
        .map(|item| item.id)
        .filter(|id| id.is_stored())
        .collect();
    (!ids.is_empty()).then(|| id_query(&ids))
}

pub fn focus_actions_for(items: &[Item]) -> Vec<FocusAction> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut actions = match items {
        [only] => match focus_query_operand(only) {
            Some(query) => {
                let mut list = Vec::new();
                if let Some(target) = registerable_volatile_def(only) {
                    list.push(FocusAction::RegisterDef(target));
                }
                list.push(FocusAction::QueryReplace(query.clone()));
                list.push(FocusAction::QueryAppend(query));
                if let Some(def_query) = definition_query_for_item(only) {
                    list.push(FocusAction::ShowAsItem(def_query));
                }
                list
            }
            None => vec![FocusAction::OpenExternal],
        },
        many => stack_query_actions(many, DefItemKind::Tag)
            .or_else(|| stack_query_actions(many, DefItemKind::Type))
            .unwrap_or_else(|| {
                let mut list = Vec::new();
                if let Some(query) = item_stack_query(many) {
                    list.push(FocusAction::QueryReplace(query));
                }
                list.push(FocusAction::OpenExternal);
                list
            }),
    };
    if items.iter().any(|item| item.id.is_stored()) {
        actions.push(FocusAction::Delete);
    }
    actions
}

/// Format selected tags as newline-separated `type:label` text for clipboard.
pub fn format_tags_for_clipboard(tags: &[TypedTag]) -> Option<String> {
    (!tags.is_empty()).then(|| {
        tags.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Resolve clipboard text from selected tags, or focused/selected Tag items.
pub fn copy_text_for_selection(
    selected_tags: &[TypedTag],
    focused: &[Item],
    selected_items: &[Item],
) -> Option<String> {
    if let Some(text) = format_tags_for_clipboard(selected_tags) {
        return Some(text);
    }
    let from_items = |items: &[Item]| -> Vec<TypedTag> {
        items
            .iter()
            .filter(|item| effective_def_kind(item) == Some(DefItemKind::Tag))
            .filter_map(|item| parse_tag_title(&definition_key(item)))
            .collect()
    };
    let tags = if !focused.is_empty() {
        from_items(focused)
    } else {
        from_items(selected_items)
    };
    format_tags_for_clipboard(&tags)
}

pub fn virtual_tag_item(tag: &TypedTag) -> Item {
    let mut item = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
    item.tags.push(
        TypedTag::new(SType::Definition, tag.to_string()),
        Origin::Builtin,
    );
    item
}

pub fn virtual_type_item(tag_type: &TagType) -> Item {
    let mut item = Item::new_empty(ItemId::Volatile(0), ItemKind::Type);
    item.tags.push(
        TypedTag::new(SType::Definition, tag_type.to_string()),
        Origin::Builtin,
    );
    item
}
