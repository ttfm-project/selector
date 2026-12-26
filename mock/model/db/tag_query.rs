use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

use ttfm::{Item, ItemKind, SearchOptions, TagType, TypedTag};

use super::filter::{
    admit_projection_tag, admit_tag_row, exact_dict_query, is_custom,
    is_custom_name, is_extra_system_attr, matches_source_mode, parse_tag_row,
    projection_exact_query, projection_query, AttrKind, Page, SourceMatch,
    TagCursor, TagFilter, TagSource, TypeEntry, TypeMatch, EXTRA_SYSTEM_ATTRS,
};
use super::{Db, CROSS_PROBE_LIMIT, TAG_CACHE_LIMIT, TAG_PAGE};
use crate::model::tags::{
    definition_key, escape_ttql_quoted, meta_wildcard_tags, tag_exact_query,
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

pub(super) struct SourceStream {
    source: TagSource,
    offset: usize,
    exhausted: bool,
    buffered: VecDeque<TypedTag>,
}

impl SourceStream {
    fn from_source(source: TagSource, seed: Option<u64>) -> Self {
        match source {
            TagSource::Static(mut tags) => {
                if let Some(s) = seed {
                    seeded_shuffle(&mut tags, s);
                }
                Self {
                    source: TagSource::Static(Vec::new()),
                    offset: tags.len(),
                    exhausted: true,
                    buffered: tags.into(),
                }
            }
            other => Self {
                source: other,
                offset: 0,
                exhausted: false,
                buffered: VecDeque::new(),
            },
        }
    }
}

pub(super) fn seeded_shuffle<T>(items: &mut [T], mut seed: u64) {
    if items.len() <= 1 {
        return;
    }
    for i in (1..items.len()).rev() {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let j = (z as usize) % (i + 1);
        items.swap(i, j);
    }
}

const RANDOM_MIX_WINDOW: usize = 4;

fn active_window_len(streams_len: usize, random: bool) -> usize {
    if random {
        streams_len.min(RANDOM_MIX_WINDOW)
    } else {
        streams_len.min(1)
    }
}

fn advance_stream_after_pop(
    streams: &mut Vec<SourceStream>,
    idx: usize,
    rr_idx: &mut usize,
    random: bool,
) {
    if !random || streams.is_empty() {
        return;
    }
    if streams[idx].buffered.is_empty() {
        if streams[idx].exhausted {
            streams.remove(idx);
            if !streams.is_empty() {
                *rr_idx = idx % active_window_len(streams.len(), true);
            }
            return;
        }
        if streams.len() > RANDOM_MIX_WINDOW {
            let drained = streams.remove(idx);
            streams.push(drained);
            *rr_idx = idx % RANDOM_MIX_WINDOW;
            return;
        }
    }
    *rr_idx = (idx + 1) % active_window_len(streams.len(), true);
}

fn partition_broad_match_tags(
    loaded: &[TypedTag],
    filter: &TagFilter,
    random_seed: Option<u64>,
) -> Vec<TypedTag> {
    let mut exact = Vec::new();
    let mut rest = Vec::new();
    for tag in loaded.iter().filter(|t| filter.admits(t)) {
        if filter.is_exact_tag(tag) {
            exact.push(tag.clone());
        } else {
            rest.push(tag.clone());
        }
    }
    if let Some(seed) = random_seed {
        seeded_shuffle(&mut exact, seed ^ 0x1111);
        seeded_shuffle(&mut rest, seed ^ 0x2222);
    }
    exact.extend(rest);
    exact
}

pub(super) struct CachedTagQuery {
    custom: bool,
    filter: TagFilter,
    random_seed: Option<u64>,
    priority: Vec<SourceStream>,
    general: Vec<SourceStream>,
    rr_idx: usize,
    loaded: Vec<TypedTag>,
    seen: HashSet<String>,
    done: bool,
}

impl CachedTagQuery {
    fn push_unique(&mut self, tag: TypedTag) {
        if self.seen.insert(tag.to_string()) {
            self.loaded.push(tag);
        }
    }

    fn is_done(&self) -> bool {
        self.done || (self.priority.is_empty() && self.general.is_empty())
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

    fn is_priority_source(src: &TagSource, filter: &TagFilter) -> bool {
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
                !filter.any.is_empty()
                    && *query == tag_glob_query(&filter.any, "")
            }
            _ => false,
        }
    }

    fn refill_stream(
        &self,
        stream: &mut SourceStream,
        custom: bool,
        filter: &TagFilter,
        random_seed: Option<u64>,
    ) {
        match &stream.source {
            TagSource::Static(_) => {
                stream.exhausted = true;
            }
            TagSource::Dictionary { query, mode } => {
                let (rows, has_more) =
                    self.rows_with_seed(query, stream.offset, random_seed);
                stream.offset += rows.len();
                stream.exhausted = rows.is_empty() || !has_more;
                for row in &rows {
                    let matched = admit_tag_row(row, custom, filter)
                        .filter(|t| matches_source_mode(*mode, filter, t));
                    if let Some(tag) = matched {
                        stream.buffered.push_back(tag);
                    }
                }
            }
            TagSource::Projection { query, mode } => {
                let (rows, has_more) = self.projection_rows_with_seed(
                    query,
                    stream.offset,
                    random_seed,
                );
                stream.offset += rows.len();
                stream.exhausted = rows.is_empty() || !has_more;
                for maybe_tag in rows {
                    let matched = maybe_tag
                        .filter(|t| admit_projection_tag(t, filter))
                        .filter(|t| matches_source_mode(*mode, filter, t));
                    if let Some(tag) = matched {
                        stream.buffered.push_back(tag);
                    }
                }
            }
        }
    }

    fn pop_next_tag(
        &self,
        streams: &mut Vec<SourceStream>,
        rr_idx: &mut usize,
        custom: bool,
        filter: &TagFilter,
        random_seed: Option<u64>,
    ) -> Option<TypedTag> {
        let random = random_seed.is_some();
        while !streams.is_empty() {
            let window = active_window_len(streams.len(), random);
            let idx = if random { *rr_idx % window } else { 0 };
            if streams[idx].buffered.is_empty() && !streams[idx].exhausted {
                self.refill_stream(
                    &mut streams[idx],
                    custom,
                    filter,
                    random_seed,
                );
            }
            if let Some(tag) = streams[idx].buffered.pop_front() {
                advance_stream_after_pop(streams, idx, rr_idx, random);
                return Some(tag);
            }
            if streams[idx].exhausted {
                streams.remove(idx);
                if !streams.is_empty() && random {
                    *rr_idx %= active_window_len(streams.len(), true);
                }
            }
        }
        None
    }

    fn advance_tag_query(
        &self,
        entry: &mut CachedTagQuery,
        custom: bool,
        filter: &TagFilter,
        target_len: usize,
    ) {
        while entry.loaded.len() < target_len && !entry.is_done() {
            let mut popped = None;
            let layers = [&mut entry.priority, &mut entry.general];
            for layer in layers {
                popped = self.pop_next_tag(
                    layer,
                    &mut entry.rr_idx,
                    custom,
                    filter,
                    entry.random_seed,
                );
                if popped.is_some() {
                    break;
                }
            }
            match popped {
                Some(tag) => entry.push_unique(tag),
                None => entry.done = true,
            }
        }
    }

    fn take_or_init_tag_cache(
        &self,
        custom: bool,
        filter: &TagFilter,
        random_seed: Option<u64>,
    ) -> CachedTagQuery {
        {
            let mut cache = self.tag_cache.borrow_mut();
            if let Some(pos) = cache.iter().position(|c| {
                c.custom == custom
                    && &c.filter == filter
                    && c.random_seed == random_seed
            }) {
                return cache.remove(pos);
            }
            let broad_match = cache.iter().rev().find(|c| {
                c.custom == custom
                    && c.is_done()
                    && (random_seed.is_some() || c.random_seed.is_none())
                    && filter.is_narrowing_of(&c.filter)
            });
            if let Some(broad) = broad_match {
                let mut loaded = partition_broad_match_tags(
                    &broad.loaded,
                    filter,
                    random_seed,
                );
                let mut seen = HashSet::with_capacity(loaded.len());
                loaded.retain(|t| seen.insert(t.to_string()));
                return CachedTagQuery {
                    custom,
                    filter: filter.clone(),
                    random_seed,
                    priority: Vec::new(),
                    general: Vec::new(),
                    rr_idx: 0,
                    loaded,
                    seen,
                    done: true,
                };
            }
        }
        let sources = self.tag_sources(custom, filter);
        let mut priority = Vec::new();
        let mut general = Vec::new();
        for (idx, src) in sources.into_iter().enumerate() {
            let stream_seed =
                random_seed.map(|s| s ^ (idx as u64).wrapping_mul(0x517c_c1b7));
            if Self::is_priority_source(&src, filter) {
                priority.push(SourceStream::from_source(src, stream_seed));
            } else {
                general.push(SourceStream::from_source(src, stream_seed));
            }
        }
        if let Some(seed) = random_seed {
            seeded_shuffle(&mut priority, seed ^ 0x3333);
            seeded_shuffle(&mut general, seed ^ 0x4444);
        }
        CachedTagQuery {
            custom,
            filter: filter.clone(),
            random_seed,
            priority,
            general,
            rr_idx: 0,
            loaded: Vec::new(),
            seen: HashSet::new(),
            done: false,
        }
    }

    fn save_tag_cache(&self, entry: CachedTagQuery) {
        let mut cache = self.tag_cache.borrow_mut();
        cache.retain(|c| {
            c.custom != entry.custom
                || c.filter != entry.filter
                || c.random_seed != entry.random_seed
        });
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
            .find(|item| definition_key(item) == exact_text)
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
            item.item_kind == ItemKind::Tag
                && definition_key(item) == exact_text
        })
    }

    pub fn find_type_item(&self, tag_type: &TagType) -> Option<Item> {
        let name = tag_type.to_string();
        // Type lookup is best-effort; search errors treat the item as absent.
        let found = self.items("type:*").ok()?;
        found.into_iter().find(|item| {
            item.item_kind == ItemKind::Type && definition_key(item) == name
        })
    }

    #[cfg(test)]
    pub(in crate::model) fn tag_page(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypedTag> {
        self.tag_page_with_seed(custom, filter, from, None)
    }

    pub(in crate::model) fn tag_page_with_seed(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        let mut entry =
            self.take_or_init_tag_cache(custom, filter, random_seed);
        let target_len = from.offset.saturating_add(TAG_PAGE);
        self.advance_tag_query(&mut entry, custom, filter, target_len);
        let start = from.offset.min(entry.loaded.len());
        let end = target_len.min(entry.loaded.len());
        let entries = entry.loaded[start..end].to_vec();
        let has_more = end < entry.loaded.len() || !entry.is_done();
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
        self.tag_page_with_seed(true, filter, from, None)
    }

    #[cfg(test)]
    pub fn system_tag_page(
        &self,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypedTag> {
        self.tag_page_with_seed(false, filter, from, None)
    }

    pub fn user_tag_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        self.tag_page_with_seed(true, filter, from, random_seed)
    }

    pub fn system_tag_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        self.tag_page_with_seed(false, filter, from, random_seed)
    }

    fn direct_type_entries(
        &self,
        custom: bool,
        filter: &TagFilter,
        random_seed: Option<u64>,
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
        if let Some(seed) = random_seed {
            let mut exact: Vec<TypeEntry> = Vec::new();
            let mut direct: Vec<TypeEntry> = Vec::new();
            for e in entries {
                if e.match_kind == TypeMatch::Exact {
                    exact.push(e);
                } else {
                    direct.push(e);
                }
            }
            seeded_shuffle(&mut exact, seed ^ 0x5555);
            seeded_shuffle(&mut direct, seed ^ 0x6666);
            exact.extend(direct);
            return exact;
        }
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

    #[cfg(test)]
    pub fn type_entry_page(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypeEntry> {
        self.type_entry_page_with_seed(custom, filter, from, None)
    }

    pub fn type_entry_page_with_seed(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypeEntry> {
        let exact_direct =
            self.direct_type_entries(custom, filter, random_seed);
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
        let mut entry =
            self.take_or_init_tag_cache(custom, filter, random_seed);
        if entry.loaded.is_empty() && !entry.is_done() {
            self.advance_tag_query(&mut entry, custom, filter, TAG_PAGE);
        }
        let mut indirect =
            Self::derive_indirect_types(&exact_direct, &entry.loaded);
        let need_total = from.offset.saturating_add(TAG_PAGE);
        while from.offset > 0
            && exact_direct.len() + indirect.len() < need_total
            && !entry.is_done()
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
        let has_more = end < all.len() || !entry.is_done();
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

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::{
        active_window_len, advance_stream_after_pop,
        partition_broad_match_tags, seeded_shuffle, SourceMatch, SourceStream,
        TagFilter, TagSource, RANDOM_MIX_WINDOW,
    };
    use crate::model::tags::parse_tag;

    fn test_stream(
        label: &str,
        buffered: usize,
        exhausted: bool,
    ) -> SourceStream {
        let queue = (0..buffered)
            .map(|i| parse_tag(&format!("{label}:v{i}")).unwrap())
            .collect::<VecDeque<_>>();
        SourceStream {
            source: TagSource::Dictionary {
                query: label.to_string(),
                mode: SourceMatch::All,
            },
            offset: 0,
            exhausted,
            buffered: queue,
        }
    }

    fn stream_name(s: &SourceStream) -> &str {
        s.source.query().unwrap_or("")
    }

    #[test]
    fn active_window_len_caps_random_streams_and_keeps_linear_one() {
        assert_eq!(active_window_len(0, true), 0);
        assert_eq!(active_window_len(2, true), 2);
        assert_eq!(active_window_len(10, true), RANDOM_MIX_WINDOW);
        assert_eq!(active_window_len(0, false), 0);
        assert_eq!(active_window_len(10, false), 1);
    }

    #[test]
    fn advance_stream_after_pop_rotates_and_removes_appropriately() {
        let mut streams = vec![
            test_stream("s0", 1, false),
            test_stream("s1", 0, false),
            test_stream("s2", 0, true),
            test_stream("s3", 2, false),
            test_stream("s4", 2, false),
            test_stream("s5", 2, false),
        ];
        let mut rr = 0;
        advance_stream_after_pop(&mut streams, 0, &mut rr, true);
        assert_eq!(rr, 1);
        assert_eq!(stream_name(&streams[0]), "s0");

        advance_stream_after_pop(&mut streams, 1, &mut rr, true);
        assert_eq!(rr, 1);
        assert_eq!(stream_name(&streams.last().unwrap()), "s1");

        advance_stream_after_pop(&mut streams, 1, &mut rr, true);
        assert_eq!(streams.len(), 5);
        assert_eq!(rr, 1);
        assert!(!streams.iter().any(|s| stream_name(s) == "s2"));

        advance_stream_after_pop(&mut streams, 1, &mut rr, false);
        assert_eq!(streams.len(), 5);
        assert_eq!(rr, 1);
    }

    #[test]
    fn partition_broad_match_tags_shuffles_extra_attrs_equally_when_random() {
        let loaded = vec![
            parse_tag("item_id:1").unwrap(),
            parse_tag("rank:0").unwrap(),
            parse_tag("extension:rs").unwrap(),
            parse_tag("filename:main.rs").unwrap(),
        ];
        let filter = TagFilter::default();

        let linear = partition_broad_match_tags(&loaded, &filter, None);
        assert_eq!(linear, loaded);

        let extra = [loaded[0].to_string(), loaded[1].to_string()];
        let mut saw_extra_in_front = false;
        for seed in 1..=30 {
            let random =
                partition_broad_match_tags(&loaded, &filter, Some(seed));
            assert_eq!(random.len(), 4);
            if extra.contains(&random[0].to_string()) {
                saw_extra_in_front = true;
                break;
            }
        }
        assert!(
            saw_extra_in_front,
            "extra attrs must shuffle equally with other tags"
        );
    }

    #[test]
    fn seeded_shuffle_is_deterministic_and_preserves_elements() {
        let orig: Vec<i32> = (0..16).collect();
        let mut a = orig.clone();
        let mut b = orig.clone();
        let mut c = orig.clone();

        seeded_shuffle(&mut a, 42);
        seeded_shuffle(&mut b, 42);
        seeded_shuffle(&mut c, 99);

        assert_eq!(a, b);
        assert_ne!(a, orig);
        assert_ne!(a, c);
        a.sort();
        assert_eq!(a, orig);
    }
}
