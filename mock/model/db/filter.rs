use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Result};
use ttfm::types::Origin;
use ttfm::{Store, TagType, TypedTag};

use crate::model::tags::{
    can_delete_library_tag, can_delete_library_type, escape_ttql_quoted,
    parse_tag, tag_glob_query,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagCursor {
    pub(super) source: usize,
    pub(super) offset: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page<T> {
    pub entries: Vec<T>,
    pub next: Option<TagCursor>,
}

/// Counts of stored items and definitions affected by a library delete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeleteSummary {
    pub affected_items: usize,
    pub stored_tag_defs: usize,
    pub stored_type_defs: usize,
}

impl DeleteSummary {
    pub fn is_empty(&self) -> bool {
        self.affected_items == 0
            && self.stored_tag_defs == 0
            && self.stored_type_defs == 0
    }
}

/// Outcome counts reported after deleting Tags or Types from the Library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeleteResult {
    pub untagged_items: usize,
    pub deleted_defs: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TypeMatch {
    Exact,
    Direct,
    Indirect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeEntry {
    pub tag_type: TagType,
    pub match_kind: TypeMatch,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagFilter {
    pub(super) kind: String,
    pub(super) label: String,
    pub(super) any: String,
}

impl TagFilter {
    pub fn new(kind: &str, label: &str) -> Self {
        Self {
            kind: kind.to_string(),
            label: label.to_string(),
            any: String::new(),
        }
    }

    pub fn any(query: &str) -> Self {
        Self {
            kind: String::new(),
            label: String::new(),
            any: query.to_string(),
        }
    }

    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "*" {
            return Self::default();
        }
        if let Some((kind, label)) = trimmed.split_once(':') {
            fn clean(part: &str) -> &str {
                match part.trim() {
                    "*" => "",
                    other => other,
                }
            }
            return Self::new(clean(kind), clean(label));
        }
        Self::any(trimmed)
    }

    pub fn admits(&self, tag: &TypedTag) -> bool {
        if !self.any.is_empty() {
            return tag.tag_type().to_string().contains(&self.any)
                || tag.label.as_str().contains(&self.any);
        }
        tag.tag_type().to_string().contains(&self.kind)
            && tag.label.as_str().contains(&self.label)
    }

    pub fn is_empty(&self) -> bool {
        self.kind.is_empty() && self.label.is_empty() && self.any.is_empty()
    }

    pub fn is_exact_tag(&self, tag: &TypedTag) -> bool {
        if self.is_empty() {
            return false;
        }
        let kind = tag.tag_type().to_string();
        let label = tag.label.as_str();
        if !self.any.is_empty() {
            return kind == self.any || label == self.any;
        }
        let kind_ok = self.kind.is_empty() || kind == self.kind;
        let label_ok = self.label.is_empty() || label == self.label;
        kind_ok && label_ok
    }

    pub fn classify_type(&self, tag_type: &TagType) -> TypeMatch {
        if self.is_empty() {
            return TypeMatch::Direct;
        }
        let term = if !self.any.is_empty() {
            self.any.as_str()
        } else if !self.kind.is_empty() {
            self.kind.as_str()
        } else {
            return TypeMatch::Indirect;
        };
        let name = tag_type.to_string();
        if name == term {
            TypeMatch::Exact
        } else if name.contains(term) {
            TypeMatch::Direct
        } else {
            TypeMatch::Indirect
        }
    }

    pub fn is_exact_type(&self, tag_type: &TagType) -> bool {
        self.classify_type(tag_type) == TypeMatch::Exact
    }

    pub fn is_narrowing_of(&self, prev: &Self) -> bool {
        if prev.is_empty() {
            return true;
        }
        if self.is_empty() {
            return false;
        }
        if !prev.any.is_empty() {
            if !self.any.is_empty() {
                return self.any.contains(&prev.any);
            }
            return self.kind.contains(&prev.any)
                || self.label.contains(&prev.any);
        }
        self.any.is_empty()
            && self.kind.contains(&prev.kind)
            && self.label.contains(&prev.label)
    }

    #[cfg(test)]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    #[cfg(test)]
    pub fn label(&self) -> &str {
        &self.label
    }

    #[cfg(test)]
    pub fn any_query(&self) -> &str {
        &self.any
    }
}

pub(super) fn is_custom(tag_type: &TagType) -> bool {
    matches!(tag_type, TagType::Custom(_))
        && !crate::model::rank_adjust::is_selector_system_tag_name(
            tag_type.as_str(),
        )
}

pub(super) fn is_custom_name(name: &str) -> bool {
    let tag_type = TagType::from(name.to_string());
    is_custom(&tag_type)
}

pub(super) fn dedup_tags(tags: &[TypedTag]) -> Result<Vec<TypedTag>> {
    if tags.is_empty() {
        bail!("削除対象のタグが指定されていません");
    }
    let mut out = Vec::new();
    for tag in tags {
        if !can_delete_library_tag(tag) {
            bail!("削除できないタグが含まれています: {tag}");
        }
        if !out.contains(tag) {
            out.push(tag.clone());
        }
    }
    Ok(out)
}

pub(super) fn dedup_types(types: &[TagType]) -> Result<Vec<TagType>> {
    if types.is_empty() {
        bail!("削除対象の Type が指定されていません");
    }
    let mut out = Vec::new();
    for tag_type in types {
        if !can_delete_library_type(tag_type) {
            bail!("削除できない Type が含まれています: {tag_type}");
        }
        if !out.contains(tag_type) {
            out.push(tag_type.clone());
        }
    }
    Ok(out)
}

fn valid_origins(store: &Store) -> Vec<Origin> {
    let mut origins = vec![Origin::Builtin, Origin::User, Origin::Plugin];
    if store.is_indexed() {
        origins.push(Origin::File);
    }
    origins
}

fn is_parquet(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|ext| ext == "parquet")
}

fn has_parquet(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| is_parquet(&entry.path()))
}

fn partition_type_name(path: &Path) -> Option<String> {
    if !path.is_dir() {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    let tag_type = ttfm::db::tags::partition_tag_type(name)?;
    has_parquet(path).then_some(tag_type)
}

fn collect_origin_types(dir: &Path, counts: &mut BTreeMap<String, usize>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(tag_type) = partition_type_name(&entry.path()) else {
            continue;
        };
        *counts.entry(tag_type).or_insert(0) += 1;
    }
}

pub(super) fn scan_tag_partitions(store: &Store) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for origin in valid_origins(store) {
        let dir = store.tags_origin_dir(origin);
        collect_origin_types(&dir, &mut counts);
    }
    counts
}

pub(super) fn admit_tag_row(
    row: &str,
    custom: bool,
    filter: &TagFilter,
) -> Option<TypedTag> {
    let tag = parse_tag_row(row)?;
    let kind_ok = is_custom(&tag.tag_type()) == custom;
    (kind_ok && filter.admits(&tag)).then_some(tag)
}

#[derive(Clone, Copy)]
pub(super) enum AttrKind {
    String,
    Integer,
}

pub(super) const EXTRA_SYSTEM_ATTRS: &[(&str, AttrKind)] = &[
    ("hash", AttrKind::String),
    ("item_id", AttrKind::Integer),
    ("item_kind", AttrKind::String),
    ("mtime", AttrKind::Integer),
    ("origin", AttrKind::String),
    ("rank", AttrKind::Integer),
    ("size", AttrKind::Integer),
];

pub(super) fn is_extra_system_attr(name: &str) -> bool {
    EXTRA_SYSTEM_ATTRS.iter().any(|(attr, _)| *attr == name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SourceMatch {
    All,
    ExactOnly,
    NonExactOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum TagSource {
    Static(Vec<TypedTag>),
    Dictionary { query: String, mode: SourceMatch },
    Projection { query: String, mode: SourceMatch },
}

#[cfg(test)]
impl TagSource {
    pub(super) fn query(&self) -> Option<&str> {
        match self {
            Self::Static(_) => None,
            Self::Dictionary { query, .. } | Self::Projection { query, .. } => {
                Some(query)
            }
        }
    }
}

pub(super) fn matches_source_mode(
    mode: SourceMatch,
    filter: &TagFilter,
    tag: &TypedTag,
) -> bool {
    match mode {
        SourceMatch::All => true,
        SourceMatch::ExactOnly => filter.is_exact_tag(tag),
        SourceMatch::NonExactOnly => !filter.is_exact_tag(tag),
    }
}

pub(super) fn exact_dict_query(type_name: &str, label: &str) -> String {
    let has_glob = |s: &str| s.contains(['*', '?', '[']);
    if has_glob(type_name) || has_glob(label) {
        return tag_glob_query(type_name, label);
    }
    let kind = escape_ttql_quoted(type_name, false);
    let val = escape_ttql_quoted(label, false);
    format!("tag:\"{kind}:{val}\"")
}

pub(super) fn projection_exact_query(
    type_name: &str,
    kind: AttrKind,
    label: &str,
) -> Option<String> {
    if label.is_empty() {
        return None;
    }
    match kind {
        AttrKind::String => {
            if label.contains(['*', '?', '[']) {
                return None;
            }
            let pat = escape_ttql_quoted(label, false);
            Some(format!("{type_name}:\"{pat}\" & {type_name}:"))
        }
        AttrKind::Integer => {
            let pure_int = type_name == "rank" || type_name == "size";
            let valid = pure_int && label.parse::<i64>().is_ok();
            valid.then(|| format!("{type_name}:{label} & {type_name}:"))
        }
    }
}

pub(super) fn projection_query(
    type_name: &str,
    kind: AttrKind,
    label: &str,
) -> Option<String> {
    if label.is_empty() {
        return Some(format!("{type_name}:"));
    }
    match kind {
        AttrKind::String => {
            let pat = escape_ttql_quoted(label, true);
            Some(format!("{type_name}:\"*{pat}*\" & {type_name}:"))
        }
        AttrKind::Integer => {
            let digits_only =
                label.chars().all(|c| c.is_ascii_digit() || c == '-');
            digits_only.then(|| format!("{type_name}:"))
        }
    }
}

pub(super) fn admit_projection_tag(tag: &TypedTag, filter: &TagFilter) -> bool {
    let label = tag.label.as_str();
    !label.is_empty()
        && label != "NULL"
        && !is_custom(&tag.tag_type())
        && filter.admits(tag)
}

pub(in crate::model) fn parse_tag_row(row: &str) -> Option<TypedTag> {
    if let Some(tag) = parse_tag(row) {
        return Some(tag);
    }
    let (kind, label) = row.split_once(':')?;
    if label.is_empty() {
        return None;
    }
    let escaped = escape_ttql_quoted(label, false);
    parse_tag(&format!("{kind}:\"{escaped}\""))
}

#[cfg(test)]
mod tests {
    use super::partition_type_name;
    use crate::test_support::TempHome;

    #[test]
    fn partition_type_name_decodes_plain_and_hive_escaped_names() {
        let dir = TempHome::new("partition-type-name");
        let plain = dir.join("type=project");
        let escaped = dir.join("type=%E6%97%A5%E6%9C%AC");
        let empty = dir.join("type=empty");
        let other = dir.join("other");

        for p in [&plain, &escaped, &empty, &other] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(plain.join("a.parquet"), b"").unwrap();
        std::fs::write(escaped.join("a.parquet"), b"").unwrap();
        std::fs::write(other.join("a.parquet"), b"").unwrap();

        assert_eq!(partition_type_name(&plain), Some("project".to_string()));
        assert_eq!(partition_type_name(&escaped), Some("日本".to_string()));
        assert_eq!(partition_type_name(&empty), None);
        assert_eq!(partition_type_name(&other), None);
    }
}
