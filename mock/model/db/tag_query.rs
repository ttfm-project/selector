use std::collections::{BTreeMap, BTreeSet, HashSet};

use ttfm::{Item, ItemKind, SearchOptions, TagType, TypedTag};

use super::filter::{
    admit_projection_tag, admit_tag_row, exact_dict_query, is_custom,
    is_custom_name, is_extra_system_attr, matches_source_mode, parse_tag_row,
    projection_exact_query, projection_query, AttrKind, Page, SourceMatch,
    TagCursor, TagFilter, TagSource, TypeEntry, TypeMatch, EXTRA_SYSTEM_ATTRS,
};
use super::{Db, CROSS_PROBE_LIMIT, TAG_CACHE_LIMIT, TAG_PAGE};
use crate::model::tags::{
    escape_ttql_quoted, item_title, meta_wildcard_tags, tag_exact_query,
    tag_glob_query, tag_text,
};

#[derive(Default)]
pub(super) struct CrossDictCache {
    exact: Option<(String, Vec<TypedTag>)>,
    partial: Option<(String, Vec<TypedTag>, bool)>,
}

impl CrossDictCache {
    pub(super) fn clear(&mut self) {
        self.exact = None;
        self.partial = None;
    }
}

pub(super) struct CachedTagQuery {
    custom: bool,
    filter: TagFilter,
    sources: Vec<TagSource>,
    loaded: Vec<TypedTag>,
    seen: HashSet<String>,
    cursor: Option<TagCursor>,
}

impl CachedTagQuery {
    fn push_unique(&mut self, tag: TypedTag) {
        if self.seen.insert(tag.to_string()) {
            self.loaded.push(tag);
        }
    }
}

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
            .filter_map(|item| parse_tag_row(&item_title(item)))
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
            .filter_map(|item| parse_tag_row(&item_title(item)))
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

    fn tag_sources(&self, custom: bool, filter: &TagFilter) -> Vec<TagSource> {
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

    fn step_source_cursor(
        sources_len: usize,
        mut at: TagCursor,
        remaining_in_source: bool,
    ) -> Option<TagCursor> {
        if remaining_in_source {
            return Some(at);
        }
        at.source += 1;
        at.offset = 0;
        (at.source < sources_len).then_some(at)
    }

    fn push_batch_tag(
        entry: &mut CachedTagQuery,
        tag: Option<TypedTag>,
        at: &mut TagCursor,
        rem_after: bool,
        sources_len: usize,
        target_len: usize,
    ) -> bool {
        at.offset += 1;
        if let Some(tag) = tag {
            entry.push_unique(tag);
            if entry.loaded.len() >= target_len {
                entry.cursor =
                    Self::step_source_cursor(sources_len, *at, rem_after);
                return true;
            }
        }
        false
    }

    fn advance_tag_query(
        &self,
        entry: &mut CachedTagQuery,
        custom: bool,
        filter: &TagFilter,
        target_len: usize,
    ) {
        while entry.loaded.len() < target_len {
            let Some(mut at) = entry.cursor else {
                return;
            };
            let sources = std::mem::take(&mut entry.sources);
            let sources_len = sources.len();
            let Some(source) = sources.get(at.source) else {
                entry.sources = sources;
                entry.cursor = None;
                return;
            };
            let done = match source {
                TagSource::Static(static_tags) => {
                    let slice = static_tags.get(at.offset..).unwrap_or(&[]);
                    let end = static_tags.len();
                    let mut filled = false;
                    for tag in slice {
                        let matched = filter.admits(tag).then(|| tag.clone());
                        let rem = at.offset + 1 < end;
                        if Self::push_batch_tag(
                            entry,
                            matched,
                            &mut at,
                            rem,
                            sources_len,
                            target_len,
                        ) {
                            filled = true;
                            break;
                        }
                    }
                    if !filled {
                        entry.cursor =
                            Self::step_source_cursor(sources_len, at, false);
                    }
                    filled
                }
                TagSource::Dictionary { query, mode } => {
                    let (rows, has_more) = self.rows(query, at.offset);
                    let last = rows.len().saturating_sub(1);
                    let mut filled = false;
                    for (idx, row) in rows.iter().enumerate() {
                        let matched = admit_tag_row(row, custom, filter)
                            .filter(|t| matches_source_mode(*mode, filter, t));
                        let rem = has_more || idx < last;
                        if Self::push_batch_tag(
                            entry,
                            matched,
                            &mut at,
                            rem,
                            sources_len,
                            target_len,
                        ) {
                            filled = true;
                            break;
                        }
                    }
                    if !filled {
                        let rem = !rows.is_empty() && has_more;
                        entry.cursor =
                            Self::step_source_cursor(sources_len, at, rem);
                    }
                    filled
                }
                TagSource::Projection { query, mode } => {
                    let (rows, has_more) =
                        self.projection_rows(query, at.offset);
                    let empty_rows = rows.is_empty();
                    let last = rows.len().saturating_sub(1);
                    let mut filled = false;
                    for (idx, maybe_tag) in rows.into_iter().enumerate() {
                        let matched = maybe_tag
                            .filter(|t| admit_projection_tag(t, filter))
                            .filter(|t| matches_source_mode(*mode, filter, t));
                        let rem = has_more || idx < last;
                        if Self::push_batch_tag(
                            entry,
                            matched,
                            &mut at,
                            rem,
                            sources_len,
                            target_len,
                        ) {
                            filled = true;
                            break;
                        }
                    }
                    if !filled {
                        let rem = !empty_rows && has_more;
                        entry.cursor =
                            Self::step_source_cursor(sources_len, at, rem);
                    }
                    filled
                }
            };
            entry.sources = sources;
            if done {
                return;
            }
        }
    }

    fn take_or_init_tag_cache(
        &self,
        custom: bool,
        filter: &TagFilter,
    ) -> CachedTagQuery {
        {
            let mut cache = self.tag_cache.borrow_mut();
            if let Some(pos) = cache
                .iter()
                .position(|c| c.custom == custom && &c.filter == filter)
            {
                return cache.remove(pos);
            }
            if let Some(broad) = cache.iter().rev().find(|c| {
                c.custom == custom
                    && c.cursor.is_none()
                    && filter.is_narrowing_of(&c.filter)
            }) {
                let mut loaded: Vec<TypedTag> = broad
                    .loaded
                    .iter()
                    .filter(|t| filter.admits(t))
                    .cloned()
                    .collect();
                loaded.sort_by_key(|t| !filter.is_exact_tag(t));
                let mut seen = HashSet::with_capacity(loaded.len());
                loaded.retain(|t| seen.insert(t.to_string()));
                return CachedTagQuery {
                    custom,
                    filter: filter.clone(),
                    sources: Vec::new(),
                    loaded,
                    seen,
                    cursor: None,
                };
            }
        }
        let sources = self.tag_sources(custom, filter);
        CachedTagQuery {
            custom,
            filter: filter.clone(),
            sources,
            loaded: Vec::new(),
            seen: HashSet::new(),
            cursor: Some(TagCursor::default()),
        }
    }

    fn save_tag_cache(&self, entry: CachedTagQuery) {
        let mut cache = self.tag_cache.borrow_mut();
        cache.retain(|c| c.custom != entry.custom || c.filter != entry.filter);
        while cache.len() >= TAG_CACHE_LIMIT {
            cache.remove(0);
        }
        cache.push(entry);
    }

    fn finds(&self, query: &str) -> bool {
        !self.short_hits(query, Some(1)).is_empty()
    }

    pub(in crate::model) fn lookup_tag_kind(
        &self,
        tag: &TypedTag,
    ) -> Option<ItemKind> {
        let type_name = tag.tag_type().to_string();
        let origins = self.partition_origins(&type_name);
        if origins == 0 {
            let excluded = self.registry.is_excluded_from_tags(&type_name)
                || is_extra_system_attr(&type_name);
            let exists = excluded && self.finds(&tag_text(tag));
            return exists.then_some(ItemKind::Volatile);
        }
        let exact_text = tag.to_string();
        let has_glob = exact_text.contains(['*', '?', '[']);
        if origins == 1 && !has_glob {
            let hits = self.short_hits(&tag_exact_query(tag), Some(1));
            return hits.first().map(|item| item.item_kind);
        }
        let label = tag.label.as_str();
        let query = tag_glob_query(&type_name, &label);
        self.short_hits(&query, None)
            .into_iter()
            .find(|item| item_title(item) == exact_text)
            .map(|item| item.item_kind)
    }

    pub(super) fn is_defined(&self, tag: &TypedTag) -> bool {
        matches!(self.lookup_tag_kind(tag), Some(ItemKind::Tag))
    }

    pub fn knows_tag(&self, tag: &TypedTag) -> bool {
        self.lookup_tag_kind(tag).is_some()
    }

    pub fn find_tag_item(&self, tag: &TypedTag) -> Option<Item> {
        let exact_text = tag.to_string();
        let kind = tag.tag_type().to_string();
        let origins = self.partition_origins(&kind);
        if origins == 0 {
            return None;
        }
        let has_glob = exact_text.contains(['*', '?', '[']);
        let query = if origins == 1 && !has_glob {
            tag_exact_query(tag)
        } else {
            tag_glob_query(&kind, &tag.label.as_str())
        };
        // Exact lookup is optional preview data; search errors yield None.
        let found = self.items(&query).ok()?;
        found.into_iter().find(|item| {
            item.item_kind == ItemKind::Tag && item_title(item) == exact_text
        })
    }

    pub fn find_type_item(&self, tag_type: &TagType) -> Option<Item> {
        let name = tag_type.to_string();
        // Type lookup is best-effort; search errors treat the item as absent.
        let found = self.items("type:*").ok()?;
        found.into_iter().find(|item| {
            item.item_kind == ItemKind::Type && item_title(item) == name
        })
    }

    pub(in crate::model) fn tag_page(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypedTag> {
        let mut entry = self.take_or_init_tag_cache(custom, filter);
        let target_len = from.offset.saturating_add(TAG_PAGE);
        self.advance_tag_query(&mut entry, custom, filter, target_len);
        let start = from.offset.min(entry.loaded.len());
        let end = target_len.min(entry.loaded.len());
        let entries = entry.loaded[start..end].to_vec();
        let has_more = end < entry.loaded.len() || entry.cursor.is_some();
        self.save_tag_cache(entry);
        Page {
            entries,
            next: has_more.then_some(TagCursor {
                source: 0,
                offset: end,
            }),
        }
    }

    pub fn user_tag_page(
        &self,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypedTag> {
        self.tag_page(true, filter, from)
    }

    pub fn system_tag_page(
        &self,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypedTag> {
        self.tag_page(false, filter, from)
    }

    fn direct_type_entries(
        &self,
        custom: bool,
        filter: &TagFilter,
    ) -> Vec<TypeEntry> {
        let mut seen = BTreeSet::new();
        for name in self.type_names() {
            if is_custom_name(&name) != custom {
                continue;
            }
            let ty = TagType::from(name.as_str());
            if filter.is_empty()
                || filter.classify_type(&ty) != TypeMatch::Indirect
            {
                seen.insert(name);
            }
        }
        if !custom {
            for tag in meta_wildcard_tags() {
                let ty = tag.tag_type();
                if filter.admits(&tag)
                    && filter.classify_type(&ty) != TypeMatch::Indirect
                {
                    seen.insert(ty.to_string());
                }
            }
        }
        let mut entries: Vec<TypeEntry> = seen
            .into_iter()
            .map(|name| {
                let tag_type = TagType::from(name);
                let match_kind = filter.classify_type(&tag_type);
                TypeEntry {
                    tag_type,
                    match_kind,
                }
            })
            .collect();
        entries.sort_by(|a, b| {
            a.match_kind.cmp(&b.match_kind).then_with(|| {
                a.tag_type.to_string().cmp(&b.tag_type.to_string())
            })
        });
        entries
    }

    fn derive_indirect_types(
        exact_direct: &[TypeEntry],
        tags: &[TypedTag],
    ) -> Vec<TypeEntry> {
        let mut seen: BTreeSet<String> = exact_direct
            .iter()
            .map(|e| e.tag_type.to_string())
            .collect();
        let mut indirect = Vec::new();
        for tag in tags {
            let tag_type = tag.tag_type();
            if seen.insert(tag_type.to_string()) {
                indirect.push(TypeEntry {
                    tag_type,
                    match_kind: TypeMatch::Indirect,
                });
            }
        }
        indirect
    }

    pub fn type_entry_page(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypeEntry> {
        let exact_direct = self.direct_type_entries(custom, filter);
        let needs_indirect = !filter.is_empty()
            && (!filter.any.is_empty() || !filter.label.is_empty());
        if !needs_indirect {
            let start = from.offset.min(exact_direct.len());
            let end = start.saturating_add(TAG_PAGE).min(exact_direct.len());
            let next = (end < exact_direct.len()).then_some(TagCursor {
                source: 0,
                offset: end,
            });
            let entries = exact_direct[start..end].to_vec();
            return Page { entries, next };
        }
        let mut entry = self.take_or_init_tag_cache(custom, filter);
        if entry.loaded.is_empty() && entry.cursor.is_some() {
            self.advance_tag_query(&mut entry, custom, filter, TAG_PAGE);
        }
        let mut indirect =
            Self::derive_indirect_types(&exact_direct, &entry.loaded);
        let need_total = from.offset.saturating_add(TAG_PAGE);
        while from.offset > 0
            && exact_direct.len() + indirect.len() < need_total
            && entry.cursor.is_some()
        {
            let next_target = entry.loaded.len().saturating_add(TAG_PAGE);
            self.advance_tag_query(&mut entry, custom, filter, next_target);
            indirect =
                Self::derive_indirect_types(&exact_direct, &entry.loaded);
        }
        let mut all = exact_direct;
        all.extend(indirect);
        let start = from.offset.min(all.len());
        let end = need_total.min(all.len());
        let has_more = end < all.len() || entry.cursor.is_some();
        let next = has_more.then_some(TagCursor {
            source: entry.loaded.len(),
            offset: end,
        });
        let entries = all[start..end].to_vec();
        self.save_tag_cache(entry);
        Page { entries, next }
    }

    #[cfg(test)]
    pub fn type_page(&self, filter: &str, from: TagCursor) -> Page<TagType> {
        let mut matching: Vec<TagType> = self
            .type_names()
            .into_iter()
            .filter(|name| name.contains(filter))
            .map(TagType::from)
            .collect();
        if !filter.is_empty() {
            matching.sort_by_key(|t| t.to_string() != filter);
        }
        let start = from.offset.min(matching.len());
        let end = start.saturating_add(TAG_PAGE).min(matching.len());
        let next = (end < matching.len()).then_some(TagCursor {
            source: 0,
            offset: end,
        });
        let entries = matching.into_iter().skip(start).take(TAG_PAGE).collect();
        Page { entries, next }
    }

    pub fn knows_type(&self, tag_type: &TagType) -> bool {
        let name = tag_type.to_string();
        !name.eq_ignore_ascii_case("null") && self.type_names().contains(&name)
    }
}
