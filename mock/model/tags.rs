use std::path::PathBuf;

use ttfm::edit::EditStrategy;
use ttfm::query::parse_nowarn;
use ttfm::tag::TagRegistry;
use ttfm::types::SType;
use ttfm::{Item, ItemKind, QueryNode, TagType, TypedTag};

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
    strategy_of(tag_type).is_some()
}

// edit_of only fails for types that cannot be edited, which is a plain "no".
pub fn can_untag(tag_type: &TagType) -> bool {
    REGISTRY.with(|registry| {
        registry
            .edit_of(tag_type)
            .is_ok_and(|edit| edit.can_untag())
    })
}

pub fn is_droppable(tag: &TypedTag) -> bool {
    matches!(tag.tag_type(), TagType::Custom(_))
        && !tag.label.as_str().contains(['*', '?'])
        && matches!(
            strategy_of(&tag.tag_type()),
            Some(EditStrategy::Append | EditStrategy::Replace)
        )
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
    let label = tag.label.as_str();
    let needs_quotes = label
        .chars()
        .any(|c| c.is_whitespace() || "&|()\"".contains(c));
    if needs_quotes {
        return format!("{}:\"{label}\"", tag.tag_type());
    }
    format!("{}:{label}", tag.tag_type())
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

pub fn tag_value(item: &Item, tag_type: SType) -> Option<String> {
    let wanted = TagType::from(tag_type);
    item.tags
        .entries
        .iter()
        .find(|entry| entry.typed_tag.tag_type() == wanted)
        .map(|entry| entry.typed_tag.label.as_str())
}

pub fn item_title(item: &Item) -> String {
    let first = item.representative.tags.first();
    tag_value(item, SType::Name)
        .or_else(|| tag_value(item, SType::Content))
        .or_else(|| first.map(|tag| tag.label.as_str()))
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
    (item.item_kind == ItemKind::File)
        .then(|| PathBuf::from(parentdir(item)).join(item_title(item)))
}

pub fn open_query(item: &Item) -> Option<String> {
    match item.item_kind {
        ItemKind::File if is_dir(item) => {
            let path = item_path(item)?;
            Some(format!("parentdir:\"{}\"", path.display()))
        }
        ItemKind::Tag => Some(item_title(item)),
        ItemKind::Type => Some(format!("{}:*", item_title(item))),
        ItemKind::File | ItemKind::Note | ItemKind::Volatile => None,
    }
}

pub fn icon_name(item: &Item) -> &'static str {
    match item.item_kind {
        ItemKind::File if is_dir(item) => "folder-symbolic",
        ItemKind::File | ItemKind::Note | ItemKind::Volatile => {
            "text-x-generic-symbolic"
        }
        ItemKind::Tag => "starred-symbolic",
        ItemKind::Type => "preferences-system-symbolic",
    }
}

pub fn display_name(item: &Item) -> String {
    let badge = match item.item_kind {
        ItemKind::File if is_dir(item) => "DIR",
        ItemKind::File => "FILE",
        ItemKind::Note => "NOTE",
        ItemKind::Volatile => "RESULT",
        ItemKind::Tag => "TAG",
        ItemKind::Type => "TYPE",
    };
    format!("[{badge}] {}", item_title(item))
}

pub fn id_query(ids: &[ttfm::types::ItemId]) -> String {
    ids.iter()
        .map(|id| format!("item_id:{}", id.as_i64()))
        .collect::<Vec<_>>()
        .join(" | ")
}
