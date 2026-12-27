use ttfm::db::BiticalType;
use ttfm::edit::EditStrategy;
use ttfm::tag::TagRegistry;
use ttfm::types::{ItemId, Origin, SType};
use ttfm::{Item, ItemKind, TagType, TypedTag};

use super::{
    definition_key, is_dir, is_meta_wildcard_tag, item_path, parse_tag_title,
    tag_text,
};

pub const FOCUS_ID_TOOLTIP_MAX: usize = 20;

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
    match item.item_kind {
        ItemKind::File if is_dir(item) => CardIdIcon::Theme("folder-symbolic"),
        ItemKind::Tag => CardIdIcon::Resource("typedtag-symbolic.svg"),
        ItemKind::Type => CardIdIcon::Resource("typedtag-type-symbolic.svg"),
        ItemKind::Volatile => match item.get_tag_value("type").as_deref() {
            Some("tag") => CardIdIcon::Resource("typedtag-symbolic.svg"),
            Some("type") => CardIdIcon::Resource("typedtag-type-symbolic.svg"),
            _ => CardIdIcon::Theme("text-x-generic-symbolic"),
        },
        _ => {
            let name = origin
                .map(super::super::identicon::origin_icon_name)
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

pub fn id_query(ids: &[ttfm::types::ItemId]) -> String {
    ids.iter()
        .map(|id| format!("item_id:{id}"))
        .collect::<Vec<_>>()
        .join(" | ")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeProperties {
    pub is_builtin: bool,
    pub strategy: Option<EditStrategy>,
    pub data_type: Option<BiticalType>,
}

fn builtin_data_type(tag_type: &TagType) -> Option<BiticalType> {
    match tag_type {
        TagType::Base(SType::Rank | SType::ItemId | SType::Filelink) => {
            Some(BiticalType::Integer)
        }
        TagType::Base(
            SType::Name
            | SType::Definition
            | SType::Hash
            | SType::Origin
            | SType::ItemKind
            | SType::Itemfile
            | SType::ItemfileType
            | SType::Itemdata,
        ) => Some(BiticalType::String),
        _ => None,
    }
}

/// Resolve edit strategy, origin kind, and stored data type for `tag_type`.
pub fn resolve_type_properties(
    registry: &TagRegistry,
    tag_type: &TagType,
) -> TypeProperties {
    let name = tag_type.to_string();
    let builtin = registry.get(&name);
    let is_builtin = builtin.is_some();
    // Only editable types have a strategy; non-editable/unknown return None.
    let strategy = registry.edit_of(tag_type).ok().map(|edit| edit.strategy());
    let data_type = if let Some(func) = builtin {
        func.index()
            .map(|idx| idx.sql_type())
            .or_else(|| builtin_data_type(tag_type))
    } else {
        registry
            .type_config(tag_type)
            .and_then(|cfg| cfg.bitical_type)
    };
    TypeProperties {
        is_builtin,
        strategy,
        data_type,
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
    match item.item_kind {
        ItemKind::Type => Some(TagType::from(definition_key(item))),
        ItemKind::Tag => parse_tag_title(&definition_key(item))
            .filter(|tag| !is_meta_wildcard_tag(tag))
            .map(|tag| tag.tag_type()),
        _ => None,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusAction {
    QueryReplace(String),
    QueryAppend(String),
    ShowAsItem(String),
    OpenExternal,
    Delete,
}

/// Escape special characters for TTQL double-quoted string literals.
pub(crate) fn escape_ttql_quoted(raw: &str, glob_meta: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' if glob_meta => out.push_str("\\\\\\\\"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '*' | '?' | '[' | ']' if glob_meta => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Format an exact TTQL `tag:"..."` query matching `tag`.
pub(crate) fn tag_exact_query(tag: &TypedTag) -> String {
    let escaped = escape_ttql_quoted(&tag.to_string(), true);
    format!("tag:\"{escaped}\"")
}

/// Format a TTQL glob `tag:"type:*filter*"` query.
pub(crate) fn tag_glob_query(type_name: &str, filter: &str) -> String {
    let kind = escape_ttql_quoted(type_name, true);
    match filter.is_empty() {
        true => format!("tag:\"{kind}:*\""),
        false => {
            let label = escape_ttql_quoted(filter, true);
            format!("tag:\"{kind}:*{label}*\"")
        }
    }
}

/// Format a tag as a query selecting the Tag definition item itself.
pub fn tag_definition_query(tag: &TypedTag) -> String {
    tag_exact_query(tag)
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

/// Format a Type as a query selecting the Type definition item itself.
pub fn type_definition_query(tag_type: &TagType) -> String {
    let name = tag_type.to_string();
    let needs_quotes = name.chars().any(|c| {
        c.is_whitespace() || c.is_control() || "&|()\"\\*?[]".contains(c)
    });
    if needs_quotes {
        let escaped = escape_ttql_quoted(&name, true);
        format!("type:\"{escaped}\"")
    } else {
        format!("type:{name}")
    }
}

/// Format multiple Types as an OR query selecting their Type definition items.
pub fn types_definition_query(types: &[TagType]) -> Option<String> {
    let parts: Vec<String> = types.iter().map(type_definition_query).collect();
    (!parts.is_empty()).then(|| parts.join(" | "))
}

fn definition_query_for_item(item: &Item) -> Option<String> {
    match item.item_kind {
        ItemKind::Tag => parse_tag_title(&definition_key(item))
            .filter(|tag| !is_meta_wildcard_tag(tag))
            .map(|t| tag_definition_query(&t)),
        ItemKind::Type => {
            Some(type_definition_query(&TagType::from(definition_key(item))))
        }
        _ => None,
    }
}

pub fn focus_query_operand(item: &Item) -> Option<String> {
    match item.item_kind {
        ItemKind::File if is_dir(item) => {
            let path = item_path(item)?;
            let escaped = escape_ttql_quoted(&path.display().to_string(), true);
            Some(format!("parentdir:\"{escaped}\""))
        }
        ItemKind::Tag => parse_tag_title(&definition_key(item))
            .map(|tag| tag_text(&tag))
            .or_else(|| Some(definition_key(item))),
        ItemKind::Type => Some(format!("{}:*", definition_key(item))),
        ItemKind::File | ItemKind::Item | ItemKind::Volatile => None,
    }
}

fn stack_query_actions(
    items: &[Item],
    expected: ItemKind,
) -> Option<Vec<FocusAction>> {
    if items.len() < 2 || !items.iter().all(|item| item.item_kind == expected) {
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
                let mut list = vec![
                    FocusAction::QueryReplace(query.clone()),
                    FocusAction::QueryAppend(query),
                ];
                if let Some(def_query) = definition_query_for_item(only) {
                    list.push(FocusAction::ShowAsItem(def_query));
                }
                list
            }
            None => vec![FocusAction::OpenExternal],
        },
        many => stack_query_actions(many, ItemKind::Tag)
            .or_else(|| stack_query_actions(many, ItemKind::Type))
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
            .filter(|item| item.item_kind == ItemKind::Tag)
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
