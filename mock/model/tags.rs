use std::path::PathBuf;

use ttfm::edit::EditStrategy;
use ttfm::query::parse_nowarn;
use ttfm::tag::TagRegistry;
use ttfm::types::{BiticalType, ItemId, SType};
use ttfm::{Item, ItemKind, Origin, QueryNode, TagType, TypedTag};

thread_local! {
    static REGISTRY: TagRegistry = TagRegistry::with_standard();
}

// edit_of only fails for types that cannot be edited, which have no strategy.
pub fn strategy_of(tag_type: &TagType) -> Option<EditStrategy> {
    REGISTRY.with(|registry| {
        registry.edit_of(tag_type).ok().map(|edit| edit.strategy())
    })
}

pub fn is_editable(tag_type: &TagType) -> bool {
    matches!(
        strategy_of(tag_type),
        Some(
            EditStrategy::Append
                | EditStrategy::Replace
                | EditStrategy::Relocate
                | EditStrategy::SetFileAttr
        )
    )
}

/// Delegate untaggability directly to TTFM's `Edit::can_untag()`.
pub fn can_untag(tag_type: &TagType) -> bool {
    REGISTRY.with(|registry| {
        registry
            .edit_of(tag_type)
            .is_ok_and(|edit| edit.can_untag())
    })
}

pub fn can_replace_tag(tag_type: &TagType) -> bool {
    matches!(
        strategy_of(tag_type),
        Some(
            EditStrategy::Append
                | EditStrategy::Replace
                | EditStrategy::Relocate
                | EditStrategy::SetFileAttr
        )
    )
}

pub fn can_change_tag_type(tag_type: &TagType) -> bool {
    if !can_replace_tag(tag_type) {
        return false;
    }
    if matches!(
        tag_type,
        TagType::Base(
            SType::Name | SType::Rank | SType::Itemdata | SType::ItemfileType
        )
    ) {
        return false;
    }
    REGISTRY.with(|registry| {
        registry
            .edit_of(tag_type)
            .is_ok_and(|edit| edit.can_untag())
    })
}

pub fn build_replace_old_query(
    old_tag: &TypedTag,
    scope_items: Option<&[ItemId]>,
) -> String {
    let tag_expr = tag_text(old_tag);
    let Some(ids) = scope_items.filter(|ids| !ids.is_empty()) else {
        return tag_expr;
    };
    format!("({}) & {tag_expr}", id_query(ids))
}

pub fn build_replace_new_tag(
    raw_type: &str,
    raw_label: &str,
) -> Result<TypedTag, &'static str> {
    let type_name = raw_type.trim().to_ascii_lowercase();
    if type_name.is_empty() {
        return Err("Type 名を入力してください");
    }
    let label = raw_label.trim();
    if label.is_empty() || label.contains(['*', '?']) {
        return Err("ラベルに空文字やワイルドカードは使えません");
    }
    let tag_type = TagType::from(type_name.as_str());
    if !can_replace_tag(&tag_type) {
        return Err("この Type には置換できません");
    }
    let candidate = format!("{type_name}:{label}");
    let quoted = if label
        .chars()
        .any(|c| c.is_whitespace() || "&|()\"".contains(c))
    {
        format!("{type_name}:\"{}\"", escape_ttql_quoted(label, false))
    } else {
        candidate
    };
    let parsed =
        parse_tag(&quoted).ok_or("Type:Label 形式で入力してください")?;
    if parsed.label.as_str().is_empty() {
        return Err("ラベルに空文字やワイルドカードは使えません");
    }
    Ok(parsed)
}

pub fn is_droppable(tag: &TypedTag) -> bool {
    matches!(tag.tag_type(), TagType::Custom(_))
        && !tag.label.as_str().contains(['*', '?'])
        && matches!(
            strategy_of(&tag.tag_type()),
            Some(EditStrategy::Append | EditStrategy::Replace)
        )
}

/// Return true when a Type in the Library pane can be fully deleted.
pub fn can_delete_library_type(tag_type: &TagType) -> bool {
    matches!(tag_type, TagType::Custom(_)) && can_untag(tag_type)
}

/// Return true when a concrete custom Tag in the Library can be deleted.
pub fn can_delete_library_tag(tag: &TypedTag) -> bool {
    can_delete_library_type(&tag.tag_type())
        && !tag.label.as_str().contains(['*', '?'])
}

// Callers ask whether the text is a single tag; a parse error means it is not.
pub fn parse_tag(text: &str) -> Option<TypedTag> {
    match parse_nowarn(text).ok()? {
        QueryNode::TypedTag(tag) => Some(tag),
        QueryNode::ColumnMatch { tag, label } => {
            Some(TypedTag::retag(tag, &label))
        }
        _ => None,
    }
}

pub fn tag_text(tag: &TypedTag) -> String {
    let is_id = matches!(
        tag.tag_type(),
        TagType::Base(SType::ItemId | SType::Filelink)
    );
    let label = if is_id {
        tag.as_str()
    } else {
        tag.label.as_str()
    };
    let needs_quotes = !is_id
        && label
            .chars()
            .any(|c| c.is_whitespace() || "&|()\"".contains(c));
    if needs_quotes {
        return format!("{}:\"{label}\"", tag.tag_type());
    }
    format!("{}:{label}", tag.tag_type())
}

/// Format a tag's label using TTFM's `TagRegistry::format_display`.
pub fn format_tag_label(tag: &TypedTag) -> String {
    let kind = tag.tag_type().to_string();
    let raw = tag.as_str();
    REGISTRY.with(|registry| registry.format_display(&kind, &raw))
}

/// Format a tag for display (`type:formatted_label`).
pub fn format_tag_display(tag: &TypedTag) -> String {
    format!("{}:{}", tag.tag_type(), format_tag_label(tag))
}

pub fn definable_type(text: &str) -> Result<TagType, &'static str> {
    let name = text.trim().to_ascii_lowercase();
    let starts_with_letter =
        name.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !starts_with_letter || !plain {
        return Err("Type 名は英字で始まる英数字と _ で入力してください");
    }
    let tag_type = TagType::from(name);
    if !matches!(tag_type, TagType::Custom(_)) {
        return Err("組み込みの Type は作成できません");
    }
    Ok(tag_type)
}

pub fn definable_tag(text: &str) -> Result<TypedTag, &'static str> {
    let trimmed = text.trim();
    let quoted = trimmed.contains(['"', '\'']);
    if !quoted && trimmed.chars().any(char::is_whitespace) {
        return Err("空白を含む値は引用符で囲んでください");
    }
    let normalized = match trimmed.split_once(':') {
        Some((type_part, label)) => {
            format!("{}:{label}", type_part.to_ascii_lowercase())
        }
        None => trimmed.to_string(),
    };
    let tag = parse_tag(&normalized)
        .ok_or("Type:Label 形式で入力してください (例: project:selector)")?;
    let label = tag.label.as_str();
    if label.is_empty() || label.contains(['*', '?']) {
        return Err("ラベルに空文字やワイルドカードは使えません");
    }
    if !is_editable(&tag.tag_type()) {
        return Err("システム管理タグは作成できません");
    }
    Ok(tag)
}

/// Collect all tags and fixed/intrinsic attributes of `item` without
/// duplicates for display in the right-pane inspector.
pub fn item_all_tags(item: &Item) -> Vec<TypedTag> {
    let mut tags = Vec::new();
    let mut push_unique = |tag: TypedTag| {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    };
    for entry in &item.tags.entries {
        push_unique(entry.typed_tag.clone());
    }
    if item.id.is_stored() {
        push_unique(TypedTag::new(SType::ItemId, item.id.as_i64()));
    }
    for tag in item.get_all_labels(&TagType::Base(SType::Name)) {
        let label = tag.label.as_str();
        if tag.tag_type() == TagType::Base(SType::Name)
            && !label.is_empty()
            && label != "NULL"
        {
            push_unique(tag);
        }
    }
    for stype in [
        SType::ItemKind,
        SType::Origin,
        SType::Rank,
        SType::Size,
        SType::Mtime,
        SType::Hash,
    ] {
        for tag in item.get_all_labels(&TagType::Base(stype)) {
            push_unique(tag);
        }
    }
    tags
}

pub fn tag_value(item: &Item, tag_type: SType) -> Option<String> {
    let wanted = TagType::from(tag_type);
    item.tags
        .entries
        .iter()
        .find(|entry| entry.typed_tag.tag_type() == wanted)
        .map(|entry| entry.typed_tag.label.as_str())
}

fn non_empty_tag(item: &Item, tag_type: SType) -> Option<String> {
    tag_value(item, tag_type).filter(|v| !v.is_empty())
}

fn non_empty_name(item: &Item) -> Option<String> {
    let name_type = TagType::Base(SType::Name);
    item.tags
        .entries
        .iter()
        .find(|entry| {
            entry.origin == Origin::User
                && entry.typed_tag.tag_type() == name_type
        })
        .map(|entry| entry.typed_tag.label.as_str())
        .filter(|v| !v.is_empty() && v != "NULL")
        .or_else(|| non_empty_tag(item, SType::Name).filter(|v| v != "NULL"))
        .or_else(|| {
            item.representative
                .tags
                .iter()
                .find(|tag| tag.tag_type() == name_type)
                .map(|tag| tag.label.as_str())
                .filter(|v| !v.is_empty() && v != "NULL")
        })
}

fn first_representative_label(item: &Item) -> Option<String> {
    item.representative
        .tags
        .first()
        .map(|tag| tag.label.as_str())
        .filter(|v| !v.is_empty())
}

/// Return the canonical identifier for `Tag` / `Type` definition items
/// (`definition` or representative), independent of display `name`.
pub fn definition_key(item: &Item) -> String {
    non_empty_tag(item, SType::Definition)
        .or_else(|| first_representative_label(item))
        .or_else(|| non_empty_name(item))
        .unwrap_or_else(|| item.id.to_string())
}

pub fn item_title(item: &Item) -> String {
    non_empty_name(item)
        .or_else(|| non_empty_tag(item, SType::Definition))
        .or_else(|| first_representative_label(item))
        .unwrap_or_else(|| item.id.to_string())
}

pub fn is_dir(item: &Item) -> bool {
    tag_value(item, SType::IsDir)
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

pub fn parentdir(item: &Item) -> String {
    tag_value(item, SType::Parentdir).unwrap_or_default()
}

pub fn item_path(item: &Item) -> Option<PathBuf> {
    if item.item_kind != ItemKind::File {
        return None;
    }
    if let Some(itemfile) = non_empty_tag(item, SType::Itemfile) {
        return Some(PathBuf::from(itemfile));
    }
    if let Some(path) = non_empty_tag(item, SType::Path) {
        return Some(PathBuf::from(path));
    }
    let parent = non_empty_tag(item, SType::Parentdir)?;
    let filename = non_empty_tag(item, SType::Filename)?;
    Some(PathBuf::from(parent).join(filename))
}

pub fn parse_tag_title(raw: &str) -> Option<TypedTag> {
    if let Some(tag) = parse_tag(raw) {
        return Some(tag);
    }
    let (kind, label) = raw.split_once(':')?;
    if label.is_empty() {
        return None;
    }
    Some(TypedTag::new(TagType::from(kind), label))
}

pub fn icon_name(item: &Item) -> &'static str {
    match item.item_kind {
        ItemKind::File if is_dir(item) => "folder-symbolic",
        ItemKind::File | ItemKind::Volatile => "text-x-generic-symbolic",
        ItemKind::Item => "ttfm-item-symbolic",
        ItemKind::Tag => "starred-symbolic",
        ItemKind::Type => "preferences-system-symbolic",
    }
}

pub fn is_meta_wildcard_tag(tag: &TypedTag) -> bool {
    matches!(tag.tag_type(), TagType::Base(SType::TypedTag | SType::Type))
        && tag.label.as_str() == "*"
}

pub fn meta_wildcard_tags() -> [TypedTag; 2] {
    [
        TypedTag::new(SType::TypedTag, "*"),
        TypedTag::new(SType::Type, "*"),
    ]
}

#[cfg(test)]
pub fn is_meta_wildcard_item(item: &Item) -> bool {
    item.item_kind == ItemKind::Tag
        && parse_tag_title(&definition_key(item))
            .is_some_and(|tag| is_meta_wildcard_tag(&tag))
}

pub fn meta_wildcard_hint(item: &Item) -> Option<&'static str> {
    if item.item_kind != ItemKind::Tag {
        return None;
    }
    let tag = parse_tag_title(&definition_key(item))?;
    if !is_meta_wildcard_tag(&tag) {
        return None;
    }
    Some(match tag.tag_type() {
        TagType::Base(SType::TypedTag) => "すべてのタグ定義アイテムを検索",
        _ => "すべての Type 定義アイテムを検索",
    })
}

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
                .map(super::identicon::origin_icon_name)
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
    let escaped = escape_ttql_quoted(&tag.to_string(), false);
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
    let needs_quotes = name
        .chars()
        .any(|c| c.is_whitespace() || "&|()\"".contains(c));
    if needs_quotes {
        let escaped = escape_ttql_quoted(&name, false);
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
            Some(format!("parentdir:\"{}\"", path.display()))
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

#[cfg(test)]
mod tests {
    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};

    use super::{
        copy_text_for_selection, focus_actions_for, format_tag_display,
        format_tag_label, format_tags_for_clipboard, parse_tag,
        tag_definition_query, tags_definition_query, type_definition_query,
        types_definition_query, virtual_tag_item, virtual_type_item,
        FocusAction,
    };

    #[test]
    fn focus_actions_resolve_query_actions_only_for_tag_type_and_dir() {
        let mut stored_tag =
            virtual_tag_item(&parse_tag("project:selector").unwrap());
        stored_tag.id = ItemId::Stored(10);
        assert_eq!(
            focus_actions_for(&[stored_tag]),
            vec![
                FocusAction::QueryReplace("project:selector".into()),
                FocusAction::QueryAppend("project:selector".into()),
                FocusAction::ShowAsItem("tag:\"project:selector\"".into()),
                FocusAction::Delete,
            ]
        );

        let spaced_tag = virtual_tag_item(&parse_tag("note:\"a b\"").unwrap());
        assert_eq!(
            focus_actions_for(&[spaced_tag]),
            vec![
                FocusAction::QueryReplace("note:\"a b\"".into()),
                FocusAction::QueryAppend("note:\"a b\"".into()),
                FocusAction::ShowAsItem("tag:\"note:a b\"".into()),
            ]
        );

        let type_item = virtual_type_item(&TagType::from("project"));
        let type_status = virtual_type_item(&TagType::from("status"));
        assert_eq!(
            focus_actions_for(std::slice::from_ref(&type_item)),
            vec![
                FocusAction::QueryReplace("project:*".into()),
                FocusAction::QueryAppend("project:*".into()),
                FocusAction::ShowAsItem("type:project".into()),
            ]
        );
        assert_eq!(
            focus_actions_for(&[type_item, type_status]),
            vec![
                FocusAction::QueryReplace("project:* | status:*".into()),
                FocusAction::QueryAppend("project:* | status:*".into()),
                FocusAction::ShowAsItem("type:project | type:status".into()),
            ]
        );

        let mut dir = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        dir.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        dir.tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
        dir.tags
            .push(TypedTag::new(SType::Filename, "docs"), Origin::File);
        dir.tags
            .push(TypedTag::new(SType::Name, "docs"), Origin::Builtin);
        assert_eq!(
            focus_actions_for(&[dir]),
            vec![
                FocusAction::QueryReplace("parentdir:\"/tmp/docs\"".into()),
                FocusAction::QueryAppend("parentdir:\"/tmp/docs\"".into()),
                FocusAction::Delete,
            ]
        );

        let mut file = Item::new_empty(ItemId::Stored(3), ItemKind::File);
        file.tags
            .push(TypedTag::new(SType::Name, "main.rs"), Origin::Builtin);
        assert_eq!(
            focus_actions_for(std::slice::from_ref(&file)),
            vec![FocusAction::OpenExternal, FocusAction::Delete]
        );

        let other = Item::new_empty(ItemId::Stored(4), ItemKind::File);
        assert_eq!(
            focus_actions_for(&[file, other]),
            vec![
                FocusAction::QueryReplace(
                    "item_id:User(3) | item_id:User(4)".into()
                ),
                FocusAction::OpenExternal,
                FocusAction::Delete,
            ]
        );

        let t1 = virtual_tag_item(&parse_tag("project:selector").unwrap());
        let t2 = virtual_tag_item(&parse_tag("status:todo").unwrap());
        assert_eq!(
            focus_actions_for(&[t1, t2]),
            vec![
                FocusAction::QueryReplace(
                    "project:selector | status:todo".into(),
                ),
                FocusAction::QueryAppend(
                    "project:selector | status:todo".into(),
                ),
                FocusAction::ShowAsItem(
                    "tag:\"project:selector\" | tag:\"status:todo\"".into(),
                ),
            ]
        );
    }

    #[test]
    fn definition_query_formats_tags_and_types_with_escaping() {
        let t1 = parse_tag("project:selector").unwrap();
        let t2 = parse_tag("note:\"a b\"").unwrap();
        assert_eq!(tag_definition_query(&t1), "tag:\"project:selector\"");
        assert_eq!(tags_definition_query(&[]), None);
        assert_eq!(
            tags_definition_query(&[t1, t2]),
            Some("tag:\"project:selector\" | tag:\"note:a b\"".into())
        );

        let k1 = TagType::from("project");
        let k2 = TagType::from("two words");
        assert_eq!(type_definition_query(&k1), "type:project");
        assert_eq!(type_definition_query(&k2), "type:\"two words\"");
        assert_eq!(types_definition_query(&[]), None);
        assert_eq!(
            types_definition_query(&[k1, TagType::from("status")]),
            Some("type:project | type:status".into())
        );
    }

    #[test]
    fn item_title_skips_empty_name_and_uses_definition() {
        let mut item = Item::new_empty(ItemId::Stored(9), ItemKind::Tag);
        item.tags
            .push(TypedTag::new(SType::Name, ""), Origin::Builtin);
        item.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::Builtin,
        );
        assert_eq!(super::item_title(&item), "project:beta");

        let mut null_tag = Item::new_empty(ItemId::Stored(10), ItemKind::Tag);
        null_tag
            .tags
            .push(TypedTag::new(SType::Name, "NULL"), Origin::User);
        null_tag.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::User,
        );
        assert_eq!(super::item_title(&null_tag), "project:beta");

        let mut null_type = Item::new_empty(ItemId::Stored(11), ItemKind::Type);
        null_type
            .tags
            .push(TypedTag::new(SType::Name, "NULL"), Origin::User);
        null_type
            .tags
            .push(TypedTag::new(SType::Definition, "mood"), Origin::User);
        assert_eq!(super::item_title(&null_type), "mood");
    }

    #[test]
    fn clipboard_copy_formats_selected_tags_as_type_colon_label() {
        let t1 = parse_tag("status:todo").unwrap();
        let t2 = parse_tag("note:\"a b\"").unwrap();
        assert_eq!(format_tags_for_clipboard(&[]), None);
        assert_eq!(
            format_tags_for_clipboard(&[t1.clone(), t2.clone()]),
            Some("status:todo\nnote:a b".to_string())
        );

        let tag_item = virtual_tag_item(&t1);
        let file_item = Item::new_empty(ItemId::Stored(5), ItemKind::File);
        assert_eq!(
            copy_text_for_selection(
                &[t2],
                std::slice::from_ref(&tag_item),
                std::slice::from_ref(&file_item),
            ),
            Some("note:a b".to_string())
        );
        assert_eq!(
            copy_text_for_selection(&[], &[tag_item.clone()], &[]),
            Some("status:todo".to_string())
        );
        assert_eq!(
            copy_text_for_selection(&[], &[], &[tag_item]),
            Some("status:todo".into())
        );
        assert_eq!(copy_text_for_selection(&[], &[], &[file_item]), None);
    }

    #[test]
    fn format_tag_display_uses_registry_format_display() {
        let kb = TypedTag::new(SType::Size, 1500_i64);
        assert_eq!(format_tag_label(&kb), "1.50KB");
        assert_eq!(format_tag_display(&kb), "size:1.50KB");

        let bytes = TypedTag::new(SType::Size, 42_i64);
        assert_eq!(format_tag_display(&bytes), "size:42B");

        let mtime = TypedTag::new(SType::Mtime, 1_700_000_000_i64);
        let mtime_lbl = format_tag_label(&mtime);
        assert_ne!(mtime_lbl, "1700000000");
        assert_eq!(mtime_lbl.len(), 16);
        assert!(mtime_lbl.contains('-'));
        assert!(mtime_lbl.contains(':'));
        assert_eq!(format_tag_display(&mtime), format!("mtime:{mtime_lbl}"));

        let plain = parse_tag("status:todo").unwrap();
        assert_eq!(format_tag_label(&plain), "todo");
        assert_eq!(format_tag_display(&plain), "status:todo");

        let item_id = parse_tag("item_id:2305843009213693952").unwrap();
        assert_eq!(format_tag_label(&item_id), "File(0)");
        assert_eq!(format_tag_display(&item_id), "item_id:File(0)");
    }

    #[test]
    fn tag_text_and_id_query_use_local_origin_form_without_quotes() {
        use super::{id_query, parse_tag, tag_text};

        for (origin, offset, expected) in [
            (Origin::File, 1_i64, "File(1)"),
            (Origin::User, 2_i64, "User(2)"),
            (Origin::Builtin, 3_i64, "Sys(3)"),
            (Origin::Plugin, 4_i64, "Plg(4)"),
        ] {
            let raw = origin.block_lo() + offset;
            let tag = TypedTag::new(SType::ItemId, raw);
            let txt = tag_text(&tag);
            assert_eq!(txt, format!("item_id:{expected}"));
            assert_eq!(parse_tag(&txt).unwrap().as_str(), expected);
            assert_eq!(
                id_query(&[ItemId::Stored(raw)]),
                format!("item_id:{expected}")
            );
        }

        let link = TypedTag::new(SType::Filelink, Origin::File.block_lo() + 9);
        let link_txt = tag_text(&link);
        assert_eq!(link_txt, "filelink:File(9)");
        assert_eq!(parse_tag(&link_txt).unwrap().as_str(), "File(9)");
    }

    #[test]
    fn type_properties_resolve_builtin_user_and_badges() {
        use ttfm::edit::EditStrategy;
        use ttfm::tag::TagRegistry;
        use ttfm::types::BiticalType;

        use super::{
            data_type_label, resolve_type_properties, strategy_label,
            type_property_badges, TypeProperties,
        };

        let registry = TagRegistry::with_standard();
        let size_props =
            resolve_type_properties(&registry, &TagType::from("size"));
        assert_eq!(
            size_props,
            TypeProperties {
                is_builtin: true,
                strategy: None,
                data_type: Some(BiticalType::Integer),
            }
        );
        assert_eq!(
            type_property_badges(&size_props),
            vec!["戦略: 編集不可", "区分: 組み込み", "型: integer"]
        );

        let filename_props =
            resolve_type_properties(&registry, &TagType::from("filename"));
        assert_eq!(
            filename_props,
            TypeProperties {
                is_builtin: true,
                strategy: Some(EditStrategy::Relocate),
                data_type: Some(BiticalType::String),
            }
        );
        assert_eq!(
            type_property_badges(&filename_props),
            vec!["戦略: Relocate", "区分: 組み込み", "型: string"]
        );

        let default_user =
            resolve_type_properties(&registry, &TagType::from("project"));
        assert_eq!(
            default_user,
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Append),
                data_type: None,
            }
        );
        assert_eq!(
            type_property_badges(&default_user),
            vec!["戦略: Append", "区分: ユーザー定義"]
        );

        let configured = TypeProperties {
            is_builtin: false,
            strategy: Some(EditStrategy::Replace),
            data_type: Some(BiticalType::String),
        };
        assert_eq!(
            type_property_badges(&configured),
            vec!["戦略: Replace", "区分: ユーザー定義", "型: string"]
        );

        assert_eq!(strategy_label(Some(EditStrategy::RemoveOnly)), "削除のみ");
        assert_eq!(strategy_label(Some(EditStrategy::SetFileAttr)), "属性更新");
        assert_eq!(
            strategy_label(Some(EditStrategy::ModifyInjection)),
            "自動注入"
        );
        assert_eq!(data_type_label(BiticalType::Double), "double");
        assert_eq!(data_type_label(BiticalType::Boolean), "boolean");
        assert_eq!(data_type_label(BiticalType::Uuid), "uuid");
    }

    #[test]
    fn focus_type_for_definition_matches_only_type_and_tag() {
        use super::focus_type_for_definition;

        let type_item = virtual_type_item(&TagType::from("project"));
        assert_eq!(
            focus_type_for_definition(&type_item),
            Some(TagType::from("project"))
        );

        let tag_item = virtual_tag_item(&parse_tag("status:todo").unwrap());
        assert_eq!(
            focus_type_for_definition(&tag_item),
            Some(TagType::from("status"))
        );

        let file = Item::new_empty(ItemId::Stored(1), ItemKind::File);
        let item = Item::new_empty(ItemId::Stored(2), ItemKind::Item);
        let volatile = Item::new_empty(ItemId::Volatile(0), ItemKind::Volatile);
        assert_eq!(focus_type_for_definition(&file), None);
        assert_eq!(focus_type_for_definition(&item), None);
        assert_eq!(focus_type_for_definition(&volatile), None);
    }

    #[test]
    fn meta_wildcard_tags_skip_definition_actions() {
        use super::{
            focus_type_for_definition, is_editable, is_meta_wildcard_item,
            is_meta_wildcard_tag, meta_wildcard_hint, meta_wildcard_tags,
        };

        let [tag_all, type_all] = meta_wildcard_tags();
        assert!(is_meta_wildcard_tag(&tag_all));
        assert!(is_meta_wildcard_tag(&type_all));
        assert!(!is_editable(&tag_all.tag_type()));
        assert!(!is_editable(&type_all.tag_type()));
        assert!(!is_meta_wildcard_tag(&parse_tag("status:todo").unwrap()));

        let tag_item = virtual_tag_item(&tag_all);
        let type_item = virtual_tag_item(&type_all);
        assert!(is_meta_wildcard_item(&tag_item));
        assert!(is_meta_wildcard_item(&type_item));
        assert_eq!(super::item_title(&tag_item), "tag:*");
        assert_eq!(super::item_title(&type_item), "type:*");
        assert!(meta_wildcard_hint(&tag_item).is_some());
        assert!(meta_wildcard_hint(&type_item).is_some());
        assert_eq!(focus_type_for_definition(&tag_item), None);
        assert_eq!(focus_type_for_definition(&type_item), None);

        assert_eq!(
            focus_actions_for(&[tag_item.clone()]),
            vec![
                FocusAction::QueryReplace("tag:*".into()),
                FocusAction::QueryAppend("tag:*".into()),
            ]
        );
        assert_eq!(
            focus_actions_for(&[type_item]),
            vec![
                FocusAction::QueryReplace("type:*".into()),
                FocusAction::QueryAppend("type:*".into()),
            ]
        );

        let todo = parse_tag("status:todo").unwrap();
        let todo_item = virtual_tag_item(&todo);
        assert_eq!(
            tags_definition_query(&[tag_all, todo]),
            Some("tag:\"status:todo\"".into())
        );
        assert_eq!(
            focus_actions_for(&[tag_item, todo_item]),
            vec![
                FocusAction::QueryReplace("tag:* | status:todo".into()),
                FocusAction::QueryAppend("tag:* | status:todo".into()),
                FocusAction::ShowAsItem("tag:\"status:todo\"".into()),
            ]
        );
    }

    #[test]
    fn item_path_prefers_itemfile_when_present() {
        use std::path::PathBuf;

        let mut item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        item.tags.push(
            TypedTag::new(
                SType::Itemfile,
                "/home/user/.ttfm/itemfile/10/a.png",
            ),
            Origin::File,
        );
        item.tags
            .push(TypedTag::new(SType::Name, "a.png"), Origin::File);
        assert_eq!(
            super::item_path(&item),
            Some(PathBuf::from("/home/user/.ttfm/itemfile/10/a.png"))
        );
    }

    #[test]
    fn itemfile_type_properties_resolve_string_remove_only() {
        use ttfm::edit::EditStrategy;
        use ttfm::tag::TagRegistry;
        use ttfm::types::BiticalType;

        let registry = TagRegistry::with_standard();
        let props = super::resolve_type_properties(
            &registry,
            &TagType::Base(SType::Itemfile),
        );
        assert!(props.is_builtin);
        assert_eq!(props.strategy, Some(EditStrategy::RemoveOnly));
        assert_eq!(props.data_type, Some(BiticalType::String));
    }

    #[test]
    fn replace_tag_helpers_validate_strategies_and_queries() {
        use super::{
            build_replace_new_tag, build_replace_old_query,
            can_change_tag_type, can_replace_tag,
        };

        assert!(can_replace_tag(&TagType::from("project")));
        assert!(can_replace_tag(&TagType::Base(SType::Name)));
        assert!(can_replace_tag(&TagType::Base(SType::Rank)));
        assert!(can_replace_tag(&TagType::Base(SType::Path)));
        assert!(can_replace_tag(&TagType::Base(SType::Mtime)));
        assert!(!can_replace_tag(&TagType::Base(SType::ItemId)));
        assert!(!can_replace_tag(&TagType::Base(SType::Itemfile)));
        assert!(!can_replace_tag(&TagType::Base(SType::Size)));

        assert!(can_change_tag_type(&TagType::from("project")));
        assert!(can_change_tag_type(&TagType::Base(SType::Path)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Name)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Rank)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Mtime)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Filename)));

        let old = parse_tag("status:todo").unwrap();
        assert_eq!(build_replace_old_query(&old, None), "status:todo");
        assert_eq!(
            build_replace_old_query(
                &old,
                Some(&[ItemId::Stored(1), ItemId::Stored(2)])
            ),
            "(item_id:User(1) | item_id:User(2)) & status:todo"
        );

        assert_eq!(
            build_replace_new_tag("project", "done").unwrap(),
            parse_tag("project:done").unwrap()
        );
        assert_eq!(
            build_replace_new_tag("name", "two words").unwrap(),
            TypedTag::new(SType::Name, "two words")
        );
        assert!(build_replace_new_tag("", "done").is_err());
        assert!(build_replace_new_tag("project", "").is_err());
        assert!(build_replace_new_tag("project", "a*").is_err());
        assert!(build_replace_new_tag("size", "10").is_err());
        assert!(build_replace_new_tag("item_id", "1").is_err());
    }

    #[test]
    fn item_path_uses_itemfile_path_or_filename_never_name() {
        use std::path::PathBuf;

        let mut housed = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        housed.tags.push(
            TypedTag::new(
                SType::Itemfile,
                "/home/user/.ttfm/itemfile/10/a.png",
            ),
            Origin::File,
        );
        housed
            .tags
            .push(TypedTag::new(SType::Path, "/a/b/real.png"), Origin::File);
        housed
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(
            super::item_path(&housed),
            Some(PathBuf::from("/home/user/.ttfm/itemfile/10/a.png"))
        );

        let mut with_path = Item::new_empty(ItemId::Stored(11), ItemKind::File);
        with_path
            .tags
            .push(TypedTag::new(SType::Path, "/a/b/real.png"), Origin::File);
        with_path
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(
            super::item_path(&with_path),
            Some(PathBuf::from("/a/b/real.png"))
        );

        let mut with_filename =
            Item::new_empty(ItemId::Stored(12), ItemKind::File);
        with_filename
            .tags
            .push(TypedTag::new(SType::Parentdir, "/a/b"), Origin::File);
        with_filename
            .tags
            .push(TypedTag::new(SType::Filename, "real.png"), Origin::File);
        with_filename
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(
            super::item_path(&with_filename),
            Some(PathBuf::from("/a/b/real.png"))
        );

        let mut name_only = Item::new_empty(ItemId::Stored(13), ItemKind::File);
        name_only
            .tags
            .push(TypedTag::new(SType::Parentdir, "/a/b"), Origin::File);
        name_only
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(super::item_path(&name_only), None);
    }

    #[test]
    fn definition_key_separates_definition_from_display_name() {
        let mut custom_tag = Item::new_empty(ItemId::Stored(20), ItemKind::Tag);
        custom_tag.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::User,
        );
        custom_tag
            .tags
            .push(TypedTag::new(SType::Name, "My Beta"), Origin::User);
        assert_eq!(super::definition_key(&custom_tag), "project:beta");
        assert_eq!(super::item_title(&custom_tag), "My Beta");
        assert_eq!(
            super::focus_type_for_definition(&custom_tag),
            Some(TagType::from("project"))
        );
        assert_eq!(
            super::focus_query_operand(&custom_tag).as_deref(),
            Some("project:beta")
        );

        let mut null_tag = Item::new_empty(ItemId::Stored(21), ItemKind::Tag);
        null_tag.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::User,
        );
        null_tag
            .tags
            .push(TypedTag::new(SType::Name, "NULL"), Origin::User);
        assert_eq!(super::definition_key(&null_tag), "project:beta");
        assert_eq!(super::item_title(&null_tag), "project:beta");
    }

    #[test]
    fn item_kind_and_new_builtin_type_properties_match_ttfm_0_2_4() {
        use ttfm::edit::EditStrategy;
        use ttfm::tag::TagRegistry;
        use ttfm::types::BiticalType;

        let item = Item::new_empty(ItemId::Stored(40), ItemKind::Item);
        assert!(!super::item_title(&item).starts_with("[ITEM] "));
        assert!(!super::can_untag(&TagType::Base(SType::ItemfileType)));
        assert!(!super::can_change_tag_type(&TagType::Base(SType::Itemdata)));
        assert!(!super::can_change_tag_type(&TagType::Base(
            SType::ItemfileType
        )));

        let reg = TagRegistry::with_standard();
        for (stype, strategy, data_type) in [
            (
                SType::Definition,
                EditStrategy::ModifyInjection,
                BiticalType::String,
            ),
            (
                SType::ItemfileType,
                EditStrategy::Replace,
                BiticalType::String,
            ),
            (SType::Itemdata, EditStrategy::Replace, BiticalType::String),
            (SType::Filelink, EditStrategy::Append, BiticalType::Integer),
        ] {
            let props =
                super::resolve_type_properties(&reg, &TagType::Base(stype));
            assert!(props.is_builtin, "{stype:?}");
            assert_eq!(props.strategy, Some(strategy), "{stype:?}");
            assert_eq!(props.data_type, Some(data_type), "{stype:?}");
        }
    }

    #[test]
    fn item_all_tags_includes_representative_name_without_non_name_repr() {
        let mut file = Item::new_empty(ItemId::Stored(30), ItemKind::File);
        file.representative =
            vec![TypedTag::new(SType::Name, "main.rs")].into();
        let file_tags = super::item_all_tags(&file);
        assert!(file_tags.contains(&TypedTag::new(SType::Name, "main.rs")));

        let mut ty = Item::new_empty(ItemId::Stored(31), ItemKind::Type);
        ty.representative = vec![TypedTag::new(SType::Type, "project")].into();
        let ty_tags = super::item_all_tags(&ty);
        assert!(!ty_tags.contains(&TypedTag::new(SType::Type, "project")));
    }

    #[test]
    fn item_id_card_helpers_format_icons_classes_copy_and_tooltip() {
        use super::{
            card_id_icon, format_item_id_copy_text, format_item_id_tooltip,
            origin_id_num_css_class, stored_origin_offset, CardIdIcon,
            FOCUS_ID_TOOLTIP_MAX,
        };

        let mk = |origin: Origin, off: i64, kind: ItemKind| {
            Item::new_empty(ItemId::Stored(origin.block_lo() + off), kind)
        };
        assert_eq!(
            stored_origin_offset(ItemId::Stored(Origin::User.block_lo() + 4)),
            Some((Origin::User, 4))
        );
        assert_eq!(stored_origin_offset(ItemId::Volatile(1)), None);

        let mut dir = mk(Origin::File, 1, ItemKind::File);
        dir.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        let file = mk(Origin::File, 2, ItemKind::File);
        let user = mk(Origin::User, 3, ItemKind::Item);
        let plugin = mk(Origin::Plugin, 4, ItemKind::Item);
        let sys = mk(Origin::Builtin, 5, ItemKind::Item);
        let tag = mk(Origin::User, 6, ItemKind::Tag);
        let ty = mk(Origin::User, 7, ItemKind::Type);
        let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
        let mut vol_search_tag =
            Item::new_empty(ItemId::Volatile(1), ItemKind::Volatile);
        vol_search_tag
            .tags
            .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
        let mut vol_search_type =
            Item::new_empty(ItemId::Volatile(2), ItemKind::Volatile);
        vol_search_type
            .tags
            .push(TypedTag::new(SType::Type, "type"), Origin::Builtin);
        let vol_plain =
            Item::new_empty(ItemId::Volatile(3), ItemKind::Volatile);

        assert_eq!(
            card_id_icon(&dir, Some(Origin::File)),
            CardIdIcon::Theme("folder-symbolic")
        );
        assert_eq!(
            card_id_icon(&tag, Some(Origin::User)),
            CardIdIcon::Resource("typedtag-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&ty, Some(Origin::User)),
            CardIdIcon::Resource("typedtag-type-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol, None),
            CardIdIcon::Resource("typedtag-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol_search_tag, None),
            CardIdIcon::Resource("typedtag-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol_search_type, None),
            CardIdIcon::Resource("typedtag-type-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol_plain, None),
            CardIdIcon::Theme("text-x-generic-symbolic")
        );
        assert_eq!(
            card_id_icon(&file, Some(Origin::File)),
            CardIdIcon::Theme("text-x-generic-symbolic")
        );
        assert_eq!(
            card_id_icon(&user, Some(Origin::User)),
            CardIdIcon::Theme("avatar-default-symbolic")
        );
        assert_eq!(
            card_id_icon(&plugin, Some(Origin::Plugin)),
            CardIdIcon::Theme("application-x-addon-symbolic")
        );
        assert_eq!(
            card_id_icon(&sys, Some(Origin::Builtin)),
            CardIdIcon::Theme("emblem-system-symbolic")
        );

        assert_eq!(origin_id_num_css_class(Origin::File), None);
        assert_eq!(
            origin_id_num_css_class(Origin::User),
            Some("origin-id-num-user")
        );
        assert_eq!(
            origin_id_num_css_class(Origin::Plugin),
            Some("origin-id-num-plugin")
        );
        assert_eq!(
            origin_id_num_css_class(Origin::Builtin),
            Some("origin-id-num-builtin")
        );

        assert_eq!(format_item_id_copy_text(&[]), None);
        assert_eq!(format_item_id_copy_text(&[vol.clone()]), None);
        assert_eq!(
            format_item_id_copy_text(&[file.clone()]).as_deref(),
            Some("item_id:File(2)")
        );
        assert_eq!(
            format_item_id_copy_text(&[
                file.clone(),
                vol.clone(),
                user.clone()
            ])
            .as_deref(),
            Some("item_id:File(2)\nitem_id:User(3)")
        );

        assert_eq!(format_item_id_tooltip(&[]), None);
        assert_eq!(
            format_item_id_tooltip(&[vol.clone()]).as_deref(),
            Some("未登録（ID なし）")
        );
        assert_eq!(
            format_item_id_tooltip(&[vol.clone(), vol_plain]).as_deref(),
            Some("2 件（未登録・ID なし）")
        );
        assert_eq!(
            format_item_id_tooltip(&[file.clone(), vol]).as_deref(),
            Some("File(2)")
        );
        assert_eq!(
            format_item_id_tooltip(&[file.clone()]).as_deref(),
            Some("File(2)")
        );
        let two = format_item_id_tooltip(&[file, user]).unwrap();
        assert_eq!(two, "2 件\nFile(2)\nUser(3)");

        let many: Vec<Item> = (0..(FOCUS_ID_TOOLTIP_MAX + 5))
            .map(|i| mk(Origin::File, i as i64, ItemKind::File))
            .collect();
        let tip = format_item_id_tooltip(&many).unwrap();
        assert!(tip.starts_with("25 件\nFile(0)\n"), "{tip}");
        assert!(tip.contains("File(19)"), "{tip}");
        assert!(!tip.contains("File(20)"), "{tip}");
        assert!(tip.ends_with("\n... 他 5 件"), "{tip}");
    }

    #[test]
    fn icon_name_uses_ttfm_item_symbolic_for_item_kind() {
        let item = Item::new_empty(ItemId::Stored(1), ItemKind::Item);
        let file = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Volatile);
        assert_eq!(super::icon_name(&item), "ttfm-item-symbolic");
        assert_eq!(super::icon_name(&file), "text-x-generic-symbolic");
        assert_eq!(super::icon_name(&vol), "text-x-generic-symbolic");
    }

    #[test]
    fn item_title_prefers_user_name_over_file_or_builtin_name() {
        let mut file = Item::new_empty(ItemId::Stored(5), ItemKind::File);
        file.tags
            .push(TypedTag::new(SType::Name, "disk.md"), Origin::File);
        assert_eq!(super::item_title(&file), "disk.md");
        file.tags
            .push(TypedTag::new(SType::Name, "Display Title"), Origin::User);
        assert_eq!(super::item_title(&file), "Display Title");
    }
}
