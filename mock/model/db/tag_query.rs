mod sources;
mod streams;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashSet};

use ttfm::{Item, ItemKind, TagType, TypedTag};

use self::sources::is_priority_source;
#[cfg(test)]
use self::streams::RANDOM_MIX_WINDOW;
use self::streams::{
    active_window_len, advance_stream_after_pop, partition_broad_match_tags,
    seeded_shuffle, SourceStream,
};
pub(super) use self::streams::{CachedTagQuery, CrossDictCache};
#[cfg(test)]
use super::filter::SourceMatch;
use super::filter::{
    admit_projection_tag, admit_tag_row, is_custom_name, is_extra_system_attr,
    matches_source_mode, Page, TagCursor, TagFilter, TagSource, TypeEntry,
    TypeMatch,
};
use super::{Db, TAG_CACHE_LIMIT, TAG_PAGE};
use crate::model::tags::{
    definition_key, meta_wildcard_tags, tag_exact_query, tag_glob_query,
    tag_text,
};

impl Db {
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
            if is_priority_source(&src, filter) {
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

    pub fn is_defined(&self, tag: &TypedTag) -> bool {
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
