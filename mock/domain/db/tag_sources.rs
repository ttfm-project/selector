use std::collections::BTreeMap;

use ttfm::{SearchOptions, TagType, TypedTag};

use super::tag_query::{TagFilter, TagScope};
use super::{Db, CROSS_PROBE_LIMIT};
use crate::domain::tags::{
    definition_key, escape_ttql_quoted, meta_wildcard_tags, parse_tag,
    tag_glob_query,
};

pub(super) fn is_custom(tag_type: &TagType) -> bool {
    matches!(tag_type, TagType::Custom(_))
        && !crate::domain::rank_adjust::is_selector_system_tag_name(
            tag_type.as_str(),
        )
}

pub(super) fn is_custom_name(name: &str) -> bool {
    let tag_type = TagType::from(name.to_string());
    is_custom(&tag_type)
}

pub(super) fn admit_tag_row(
    row: &str,
    scope: TagScope,
    filter: &TagFilter,
) -> Option<TypedTag> {
    let tag = parse_tag_row(row)?;
    let kind_ok = scope.matches_type(&tag.tag_type());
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

pub(crate) fn parse_tag_row(row: &str) -> Option<TypedTag> {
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

impl Db {
    fn collect_tag_source_specs(
        &self,
        scope: TagScope,
        kind_filter: &str,
    ) -> Vec<(String, Option<AttrKind>)> {
        let mut ordered = BTreeMap::new();
        self.ensure_tag_partitions_loaded();
        if let Some(parts) = self.tag_partitions.borrow().as_ref() {
            for name in parts.keys() {
                let role_ok = match scope {
                    TagScope::User => is_custom_name(name),
                    TagScope::System => {
                        !is_custom_name(name) && !is_extra_system_attr(name)
                    }
                    TagScope::All => !is_extra_system_attr(name),
                };
                if role_ok && name.contains(kind_filter) {
                    ordered.insert(name.clone(), None);
                }
            }
        }
        if scope.includes_system() {
            for &(name, kind) in EXTRA_SYSTEM_ATTRS {
                if name.contains(kind_filter) {
                    ordered.insert(name.to_string(), Some(kind));
                }
            }
        }
        let mut specs: Vec<(String, Option<AttrKind>)> =
            ordered.into_iter().collect();
        if !kind_filter.is_empty() {
            specs.sort_by_key(|(name, _)| name != kind_filter);
        }
        specs
    }

    fn push_partition_source(
        out: &mut Vec<TagSource>,
        name: &str,
        proj: Option<AttrKind>,
        label: &str,
        exact_query: bool,
        mode: SourceMatch,
    ) {
        match proj {
            None => {
                let query = if exact_query {
                    exact_dict_query(name, label)
                } else {
                    tag_glob_query(name, label)
                };
                out.push(TagSource::Dictionary { query, mode });
            }
            Some(kind) => {
                if let Some(query) = projection_query(name, kind, label) {
                    out.push(TagSource::Projection { query, mode });
                }
            }
        }
    }

    fn push_meta_sources(out: &mut Vec<TagSource>, tags: Vec<TypedTag>) {
        if !tags.is_empty() {
            out.push(TagSource::Static(tags));
        }
    }

    fn cross_exact_tags(&self, term: &str) -> Vec<TypedTag> {
        if let Some((cached, tags)) = &self.cross_dict_cache.borrow().exact {
            if cached == term {
                return tags.clone();
            }
        }
        let pat = escape_ttql_quoted(term, true);
        let query = format!("tag:\"*:{pat}\"");
        self.count_tag_query();
        let tags: Vec<TypedTag> = self
            .short_hits(&query, None)
            .iter()
            .filter_map(|item| parse_tag_row(&definition_key(item)))
            .collect();
        self.cross_dict_cache.borrow_mut().exact =
            Some((term.to_string(), tags.clone()));
        tags
    }

    fn cross_partial_tags(&self, term: &str) -> Option<Vec<TypedTag>> {
        if let Some((cached, tags, complete)) =
            &self.cross_dict_cache.borrow().partial
        {
            if cached == term {
                return complete.then(|| tags.clone());
            }
        }
        let pat = escape_ttql_quoted(term, true);
        let query = format!("tag:\"*:*{pat}*\"");
        self.count_tag_query();
        let options = SearchOptions {
            n: Some(CROSS_PROBE_LIMIT),
            offset: Some(0),
            cache: false,
            short: true,
            ..SearchOptions::default()
        };
        let found = ttfm::search::search_nowarn(
            &self.store,
            &self.registry,
            &query,
            options,
        );
        let Ok(found) = found else {
            return None;
        };
        if found.has_more {
            self.cross_dict_cache.borrow_mut().partial =
                Some((term.to_string(), Vec::new(), false));
            return None;
        }
        let tags: Vec<TypedTag> = found
            .results
            .iter()
            .filter_map(|item| parse_tag_row(&definition_key(item)))
            .collect();
        self.cross_dict_cache.borrow_mut().partial =
            Some((term.to_string(), tags.clone(), true));
        Some(tags)
    }

    fn probe_string_projection(
        &self,
        name: &str,
        label: &str,
    ) -> Option<Vec<TypedTag>> {
        let query = projection_query(name, AttrKind::String, label)?;
        let (rows, has_more) = self.projection_rows(&query, 0);
        if has_more {
            return None;
        }
        Some(rows.into_iter().flatten().collect())
    }

    fn push_proj_split_or_fallback(
        &self,
        exact_out: &mut Vec<TagSource>,
        non_exact_out: &mut Vec<TagSource>,
        name: &str,
        kind: AttrKind,
        term: &str,
        filter: &TagFilter,
    ) {
        if matches!(kind, AttrKind::String) {
            if let Some(rows) = self.probe_string_projection(name, term) {
                let mut exact = Vec::new();
                let mut rest = Vec::new();
                for tag in rows {
                    if !admit_projection_tag(&tag, filter) {
                        continue;
                    }
                    if filter.is_exact_tag(&tag) {
                        exact.push(tag);
                    } else {
                        rest.push(tag);
                    }
                }
                Self::push_meta_sources(exact_out, exact);
                Self::push_meta_sources(non_exact_out, rest);
                return;
            }
        }
        let has_exact = projection_exact_query(name, kind, term)
            .map(|query| {
                exact_out.push(TagSource::Projection {
                    query,
                    mode: SourceMatch::ExactOnly,
                });
            })
            .is_some();
        if let Some(query) = projection_query(name, kind, term) {
            let mode = if has_exact {
                SourceMatch::NonExactOnly
            } else {
                SourceMatch::All
            };
            non_exact_out.push(TagSource::Projection { query, mode });
        }
    }

    fn push_exact_dict_cross(
        &self,
        out: &mut Vec<TagSource>,
        scope: TagScope,
        filter: &TagFilter,
        term: &str,
        any: &str,
        specs: &[(String, Option<AttrKind>)],
    ) {
        let has_dict = specs.iter().any(|(name, proj)| {
            proj.is_none() && (any.is_empty() || name != any)
        });
        if !has_dict {
            return;
        }
        let tags: Vec<TypedTag> = self
            .cross_exact_tags(term)
            .into_iter()
            .filter(|t| {
                scope.matches_type(&t.tag_type())
                    && filter.admits(t)
                    && filter.is_exact_tag(t)
                    && (any.is_empty() || t.tag_type().to_string() != any)
            })
            .collect();
        Self::push_meta_sources(out, tags);
    }

    fn push_non_exact_dict_sources(
        &self,
        out: &mut Vec<TagSource>,
        scope: TagScope,
        filter: &TagFilter,
        term: &str,
        any: &str,
        specs: &[(String, Option<AttrKind>)],
    ) {
        let dict_names: Vec<&str> = specs
            .iter()
            .filter(|(name, proj)| {
                proj.is_none() && (any.is_empty() || !name.contains(any))
            })
            .map(|(name, _)| name.as_str())
            .collect();
        if dict_names.is_empty() {
            return;
        }
        if let [only] = dict_names.as_slice() {
            Self::push_partition_source(
                out,
                only,
                None,
                term,
                false,
                SourceMatch::NonExactOnly,
            );
            return;
        }
        if let Some(all) = self.cross_partial_tags(term) {
            let filtered: Vec<TypedTag> = all
                .into_iter()
                .filter(|t| {
                    let kind = t.tag_type().to_string();
                    scope.matches_type(&t.tag_type())
                        && filter.admits(t)
                        && !filter.is_exact_tag(t)
                        && (any.is_empty() || !kind.contains(any))
                })
                .collect();
            Self::push_meta_sources(out, filtered);
            return;
        }
        for name in dict_names {
            Self::push_partition_source(
                out,
                name,
                None,
                term,
                false,
                SourceMatch::NonExactOnly,
            );
        }
    }

    fn push_term_sources(
        &self,
        out: &mut Vec<TagSource>,
        scope: TagScope,
        filter: &TagFilter,
        term: &str,
        any: &str,
        specs: &[(String, Option<AttrKind>)],
    ) {
        if !any.is_empty() {
            for (name, proj) in specs {
                if name == any {
                    Self::push_partition_source(
                        out,
                        name,
                        *proj,
                        "",
                        false,
                        SourceMatch::All,
                    );
                }
            }
        }
        self.push_exact_dict_cross(out, scope, filter, term, any, specs);

        let mut proj_rest = Vec::new();
        if scope.includes_system() {
            for (name, proj) in specs {
                let Some(kind) = *proj else {
                    continue;
                };
                if !any.is_empty() && name == any {
                    continue;
                }
                let mut rest = Vec::new();
                self.push_proj_split_or_fallback(
                    out, &mut rest, name, kind, term, filter,
                );
                if any.is_empty() || !name.contains(any) {
                    proj_rest.extend(rest);
                }
            }
        }
        if !any.is_empty() {
            for (name, proj) in specs {
                if name != any && name.contains(any) {
                    Self::push_partition_source(
                        out,
                        name,
                        *proj,
                        "",
                        false,
                        SourceMatch::NonExactOnly,
                    );
                }
            }
        }
        self.push_non_exact_dict_sources(out, scope, filter, term, any, specs);
        out.extend(proj_rest);
    }

    pub(super) fn tag_sources(
        &self,
        scope: TagScope,
        filter: &TagFilter,
    ) -> Vec<TagSource> {
        let mut exact_meta = Vec::new();
        let mut other_meta = Vec::new();
        if scope.includes_system() {
            for tag in meta_wildcard_tags() {
                if !filter.admits(&tag) {
                    continue;
                }
                if filter.is_exact_tag(&tag) {
                    exact_meta.push(tag);
                } else {
                    other_meta.push(tag);
                }
            }
        }

        let mut out = Vec::new();
        Self::push_meta_sources(&mut out, exact_meta);

        if !filter.any.is_empty() {
            let specs = self.collect_tag_source_specs(scope, "");
            self.push_term_sources(
                &mut out,
                scope,
                filter,
                &filter.any,
                &filter.any,
                &specs,
            );
            Self::push_meta_sources(&mut out, other_meta);
            return out;
        }

        let specs = self.collect_tag_source_specs(scope, &filter.kind);
        if filter.label.is_empty() {
            if filter.is_empty() && scope == TagScope::All {
                // Keep dictionary tags in TTFM global rank asc/desc order.
                out.push(TagSource::Dictionary {
                    query: "tag:*".to_string(),
                    mode: SourceMatch::All,
                });
                for (name, proj) in specs {
                    if proj.is_some() {
                        Self::push_partition_source(
                            &mut out,
                            &name,
                            proj,
                            "",
                            false,
                            SourceMatch::All,
                        );
                    }
                }
                Self::push_meta_sources(&mut out, other_meta);
                return out;
            }
            if filter.is_empty() {
                Self::push_meta_sources(
                    &mut out,
                    std::mem::take(&mut other_meta),
                );
            }
            for (name, proj) in specs {
                Self::push_partition_source(
                    &mut out,
                    &name,
                    proj,
                    "",
                    false,
                    SourceMatch::All,
                );
            }
            Self::push_meta_sources(&mut out, other_meta);
            return out;
        }
        if !filter.kind.is_empty() {
            for (name, proj) in specs {
                if name != filter.kind {
                    Self::push_partition_source(
                        &mut out,
                        &name,
                        proj,
                        &filter.label,
                        false,
                        SourceMatch::All,
                    );
                    continue;
                }
                match proj {
                    None => {
                        let exact_q = self.partition_origins(&name) == 1
                            && !name.contains(['*', '?', '['])
                            && !filter.label.contains(['*', '?', '[']);
                        Self::push_partition_source(
                            &mut out,
                            &name,
                            None,
                            &filter.label,
                            exact_q,
                            SourceMatch::ExactOnly,
                        );
                        Self::push_partition_source(
                            &mut out,
                            &name,
                            None,
                            &filter.label,
                            false,
                            SourceMatch::NonExactOnly,
                        );
                    }
                    Some(kind) => {
                        let mut rest = Vec::new();
                        self.push_proj_split_or_fallback(
                            &mut out,
                            &mut rest,
                            &name,
                            kind,
                            &filter.label,
                            filter,
                        );
                        out.extend(rest);
                    }
                }
            }
            Self::push_meta_sources(&mut out, other_meta);
            return out;
        }
        self.push_term_sources(
            &mut out,
            scope,
            filter,
            &filter.label,
            "",
            &specs,
        );
        Self::push_meta_sources(&mut out, other_meta);
        out
    }

    #[cfg(test)]
    pub(crate) fn partition_sources(
        &self,
        custom: bool,
        filter: &TagFilter,
    ) -> Vec<String> {
        let scope = if custom {
            TagScope::User
        } else {
            TagScope::System
        };
        self.tag_sources(scope, filter)
            .into_iter()
            .filter_map(|src| src.query().map(str::to_string))
            .collect()
    }
}

pub(super) fn is_priority_source(src: &TagSource, filter: &TagFilter) -> bool {
    if filter.is_empty() {
        return false;
    }
    match src {
        TagSource::Static(tags) => {
            !tags.is_empty() && tags.iter().all(|t| filter.is_exact_tag(t))
        }
        TagSource::Dictionary {
            mode: SourceMatch::ExactOnly,
            ..
        }
        | TagSource::Projection {
            mode: SourceMatch::ExactOnly,
            ..
        } => true,
        TagSource::Dictionary {
            query,
            mode: SourceMatch::All,
        } => {
            !filter.any.is_empty() && *query == tag_glob_query(&filter.any, "")
        }
        _ => false,
    }
}
