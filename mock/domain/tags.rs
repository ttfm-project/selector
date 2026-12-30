use std::path::PathBuf;

use ttfm::edit::EditStrategy;
use ttfm::query::parse_nowarn;
use ttfm::tag::TagRegistry;
use ttfm::types::{ItemId, SType};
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
    let tag_expr = tag_exact_search_query(old_tag);
    let Some(ids) = scope_items.filter(|ids| !ids.is_empty()) else {
        return tag_expr;
    };
    format!("({}) & {tag_expr}", id_query(ids))
}

pub(crate) fn validate_custom_type_name(
    name: &str,
) -> Result<(), &'static str> {
    let starts_with_letter =
        name.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !starts_with_letter || !plain {
        return Err("Type 名は英字で始まる英数字と _ で入力してください");
    }
    Ok(())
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
    if matches!(tag_type, TagType::Custom(_)) {
        validate_custom_type_name(&type_name)?;
    }
    if !can_replace_tag(&tag_type) {
        return Err("この Type には置換できません");
    }
    let candidate = format!("{type_name}:{label}");
    let quoted = if label
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "&|()\"\\".contains(c))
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

pub fn is_drop_addable(tag: &TypedTag) -> bool {
    is_droppable(tag)
        || (crate::operations::path_card::is_relocate_tag(&tag.tag_type())
            && !tag.label.as_str().is_empty()
            && !tag.label.as_str().contains(['*', '?']))
}

/// Return true when a Type in the Library pane can be fully deleted.
pub fn can_delete_library_type(tag_type: &TagType) -> bool {
    matches!(tag_type, TagType::Custom(_))
        && validate_custom_type_name(&tag_type.to_string()).is_ok()
        && can_untag(tag_type)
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
        && label.chars().any(|c| {
            c.is_whitespace() || c.is_control() || "&|()\"\\".contains(c)
        });
    if needs_quotes {
        let escaped = escape_ttql_quoted(&label, false);
        return format!("{}:\"{escaped}\"", tag.tag_type());
    }
    format!("{}:{label}", tag.tag_type())
}

/// Format an exact TTQL tag search expression escaping glob metacharacters.
pub fn tag_exact_search_query(tag: &TypedTag) -> String {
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
        && label.chars().any(|c| {
            c.is_whitespace() || c.is_control() || "&|()\"\\*?[]".contains(c)
        });
    if needs_quotes {
        let escaped = escape_ttql_quoted(&label, true);
        return format!("{}:\"{escaped}\"", tag.tag_type());
    }
    format!("{}:{label}", tag.tag_type())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefItemKind {
    Tag,
    Type,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VolatileDefTarget {
    Tag(TypedTag),
    Type(TagType),
}

/// Treat both stored Tag/Type items and volatile `type:tag` / `type:type`
/// definition rows returned by TTFM uniformly as definition items.
pub fn effective_def_kind(item: &Item) -> Option<DefItemKind> {
    match item.item_kind {
        ItemKind::Tag => Some(DefItemKind::Tag),
        ItemKind::Type => Some(DefItemKind::Type),
        ItemKind::Volatile => match item.get_tag_value("type").as_deref() {
            Some("tag") => Some(DefItemKind::Tag),
            Some("type") => Some(DefItemKind::Type),
            _ => None,
        },
        _ => None,
    }
}

/// Return the DB registration target when `item` is an unstored custom tag or
/// type definition that can be persisted via 「登録」.
pub fn registerable_volatile_def(item: &Item) -> Option<VolatileDefTarget> {
    if item.id.is_stored() {
        return None;
    }
    match effective_def_kind(item)? {
        DefItemKind::Tag => {
            let tag = parse_tag_title(&definition_key(item))?;
            (!is_meta_wildcard_tag(&tag) && can_delete_library_tag(&tag))
                .then_some(VolatileDefTarget::Tag(tag))
        }
        DefItemKind::Type => {
            let tag_type = definable_type(&definition_key(item)).ok()?;
            Some(VolatileDefTarget::Type(tag_type))
        }
    }
}

/// Format a query that targets `item` for edits (handles Tag/Type defs).
pub fn item_edit_query(item: &Item) -> Option<String> {
    match effective_def_kind(item) {
        Some(DefItemKind::Tag) => parse_tag_title(&definition_key(item))
            .map(|t| tag_definition_query(&t)),
        Some(DefItemKind::Type) => {
            Some(type_definition_query(&TagType::from(definition_key(item))))
        }
        None if item.id.is_stored() => Some(id_query(&[item.id])),
        None => None,
    }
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
    validate_custom_type_name(&name)?;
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
    if matches!(tag.tag_type(), TagType::Custom(_)) {
        validate_custom_type_name(&tag.tag_type().to_string())?;
    }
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
        ItemKind::File => "text-x-generic-symbolic",
        ItemKind::Volatile => match item.get_tag_value("type").as_deref() {
            Some("tag") => "typedtag-symbolic",
            Some("type") => "typedtag-type-symbolic",
            _ => "text-x-generic-symbolic",
        },
        ItemKind::Item => "ttfm-item-symbolic",
        ItemKind::Tag => "typedtag-symbolic",
        ItemKind::Type => "typedtag-type-symbolic",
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

/// Format an OR query matching the given `ItemId`s.
pub fn id_query(ids: &[ItemId]) -> String {
    ids.iter()
        .map(|id| format!("item_id:{id}"))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Format a tag as a query selecting the Tag definition item itself.
pub fn tag_definition_query(tag: &TypedTag) -> String {
    tag_exact_query(tag)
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeProperties {
    pub is_builtin: bool,
    pub strategy: Option<EditStrategy>,
    pub data_type: Option<ttfm::db::BiticalType>,
}

fn builtin_data_type(tag_type: &TagType) -> Option<ttfm::db::BiticalType> {
    use ttfm::db::BiticalType;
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

#[cfg(test)]
mod tests;
