use std::collections::BTreeMap;

use ttfm::{SearchOptions, TypedTag};

use super::super::filter::{
    admit_projection_tag, exact_dict_query, is_custom, is_custom_name,
    is_extra_system_attr, parse_tag_row, projection_exact_query,
    projection_query, AttrKind, SourceMatch, TagFilter, TagSource,
    EXTRA_SYSTEM_ATTRS,
};
use super::super::{Db, CROSS_PROBE_LIMIT};
use crate::model::tags::{
    definition_key, escape_ttql_quoted, meta_wildcard_tags, tag_glob_query,
};

impl Db {
    fn collect_tag_source_specs(
        &self,
        custom: bool,
        kind_filter: &str,
    ) -> Vec<(String, Option<AttrKind>)> {
        let mut ordered = BTreeMap::new();
        for name in self.tag_partitions().into_keys() {
            let role_ok = if custom {
                is_custom_name(&name)
            } else {
                !is_custom_name(&name) && !is_extra_system_attr(&name)
            };
            if role_ok && name.contains(kind_filter) {
                ordered.insert(name, None);
            }
        }
        if !custom {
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
        custom: bool,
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
                is_custom(&t.tag_type()) == custom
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
        custom: bool,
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
                    is_custom(&t.tag_type()) == custom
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
        custom: bool,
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
        self.push_exact_dict_cross(out, custom, filter, term, any, specs);

        let mut proj_rest = Vec::new();
        if !custom {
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
        self.push_non_exact_dict_sources(out, custom, filter, term, any, specs);
        out.extend(proj_rest);
    }

    pub(super) fn tag_sources(
        &self,
        custom: bool,
        filter: &TagFilter,
    ) -> Vec<TagSource> {
        let mut exact_meta = Vec::new();
        let mut other_meta = Vec::new();
        if !custom {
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
            let specs = self.collect_tag_source_specs(custom, "");
            self.push_term_sources(
                &mut out,
                custom,
                filter,
                &filter.any,
                &filter.any,
                &specs,
            );
            Self::push_meta_sources(&mut out, other_meta);
            return out;
        }

        let specs = self.collect_tag_source_specs(custom, &filter.kind);
        if filter.label.is_empty() {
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
            custom,
            filter,
            &filter.label,
            "",
            &specs,
        );
        Self::push_meta_sources(&mut out, other_meta);
        out
    }

    #[cfg(test)]
    pub(in crate::model) fn partition_sources(
        &self,
        custom: bool,
        filter: &TagFilter,
    ) -> Vec<String> {
        self.tag_sources(custom, filter)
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
