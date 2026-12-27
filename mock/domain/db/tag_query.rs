use std::collections::{BTreeSet, HashSet, VecDeque};

use ttfm::{Item, ItemKind, TagType, TypedTag};

use super::tag_sources::{
    admit_projection_tag, admit_tag_row, is_custom_name, is_extra_system_attr,
    is_priority_source, matches_source_mode, parse_tag_row, projection_query,
    TagSource, EXTRA_SYSTEM_ATTRS,
};
use super::{Db, TAG_CACHE_LIMIT, TAG_PAGE};
use crate::domain::tags::{
    definition_key, meta_wildcard_tags, tag_exact_query, tag_glob_query,
    tag_text,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TagScope {
    User,
    System,
    All,
}

impl TagScope {
    pub(super) fn from_custom(custom: bool) -> Self {
        if custom {
            Self::User
        } else {
            Self::System
        }
    }

    pub(super) fn matches_type(self, tag_type: &TagType) -> bool {
        match self {
            Self::User => super::tag_sources::is_custom(tag_type),
            Self::System => !super::tag_sources::is_custom(tag_type),
            Self::All => true,
        }
    }

    pub(super) fn includes_system(self) -> bool {
        matches!(self, Self::System | Self::All)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagCursor {
    pub(super) source: usize,
    pub(super) offset: usize,
}

impl TagCursor {
    pub fn offset(self) -> usize {
        self.offset
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page<T> {
    pub entries: Vec<T>,
    pub next: Option<TagCursor>,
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
}

#[derive(Default)]
pub(super) struct CrossDictCache {
    pub(super) exact: Option<(String, Vec<TypedTag>)>,
    pub(super) partial: Option<(String, Vec<TypedTag>, bool)>,
}

impl CrossDictCache {
    pub(super) fn clear(&mut self) {
        self.exact = None;
        self.partial = None;
    }
}

pub(super) struct SourceStream {
    pub(super) source: TagSource,
    pub(super) offset: usize,
    pub(super) exhausted: bool,
    pub(super) buffered: VecDeque<TypedTag>,
}

impl SourceStream {
    pub(super) fn from_source(source: TagSource, seed: Option<u64>) -> Self {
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

pub(super) const RANDOM_MIX_WINDOW: usize = 4;

pub(super) fn active_window_len(streams_len: usize, random: bool) -> usize {
    if random {
        streams_len.min(RANDOM_MIX_WINDOW)
    } else {
        streams_len.min(1)
    }
}

pub(super) fn advance_stream_after_pop(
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

pub(super) fn partition_broad_match_tags(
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
    pub(super) scope: TagScope,
    pub(super) filter: TagFilter,
    pub(super) random_seed: Option<u64>,
    pub(super) priority: Vec<SourceStream>,
    pub(super) general: Vec<SourceStream>,
    pub(super) rr_idx: usize,
    pub(super) loaded: Vec<TypedTag>,
    pub(super) seen: HashSet<String>,
    pub(super) done: bool,
}

impl CachedTagQuery {
    pub(super) fn push_unique(&mut self, tag: TypedTag) {
        if self.seen.insert(tag.to_string()) {
            self.loaded.push(tag);
        }
    }

    pub(super) fn is_done(&self) -> bool {
        self.done || (self.priority.is_empty() && self.general.is_empty())
    }
}

impl Db {
    fn refill_stream(
        &self,
        stream: &mut SourceStream,
        scope: TagScope,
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
                    let matched = admit_tag_row(row, scope, filter)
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
        scope: TagScope,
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
                    scope,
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
        scope: TagScope,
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
                    scope,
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
        scope: TagScope,
        filter: &TagFilter,
        random_seed: Option<u64>,
    ) -> CachedTagQuery {
        {
            let mut cache = self.tag_cache.borrow_mut();
            if let Some(pos) = cache.iter().position(|c| {
                c.scope == scope
                    && &c.filter == filter
                    && c.random_seed == random_seed
            }) {
                return cache.remove(pos);
            }
            let broad_match = cache.iter().rev().find(|c| {
                c.scope == scope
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
                    scope,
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
        let sources = self.tag_sources(scope, filter);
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
            scope,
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
            c.scope != entry.scope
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

    pub(crate) fn lookup_tag_kind(&self, tag: &TypedTag) -> Option<ItemKind> {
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
    pub(crate) fn tag_page(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypedTag> {
        self.tag_page_with_seed(custom, filter, from, None)
    }

    pub(crate) fn tag_page_with_seed(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        self.tag_page_for_scope(
            TagScope::from_custom(custom),
            filter,
            from,
            random_seed,
        )
    }

    fn tag_page_for_scope(
        &self,
        scope: TagScope,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        let mut entry = self.take_or_init_tag_cache(scope, filter, random_seed);
        let target_len = from.offset.saturating_add(TAG_PAGE);
        self.advance_tag_query(&mut entry, scope, filter, target_len);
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

    pub fn all_tag_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        self.tag_page_for_scope(TagScope::All, filter, from, random_seed)
    }

    pub fn tags_for_type_page_with_seed(
        &self,
        tag_type: &TagType,
        filter: &TagFilter,
        offset: usize,
        limit: usize,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        if limit == 0 {
            return Page {
                entries: Vec::new(),
                next: None,
            };
        }
        let type_name = tag_type.to_string();
        if !filter.kind.is_empty() && !type_name.contains(&filter.kind) {
            return Page {
                entries: Vec::new(),
                next: None,
            };
        }
        let label_filter = if !filter.label.is_empty() {
            filter.label.as_str()
        } else if !filter.any.is_empty() && !type_name.contains(&filter.any) {
            filter.any.as_str()
        } else {
            ""
        };
        if matches!(type_name.as_str(), "tag" | "type") {
            let mut tags: Vec<TypedTag> = meta_wildcard_tags()
                .into_iter()
                .filter(|t| {
                    t.tag_type() == *tag_type
                        && (label_filter.is_empty()
                            || t.label.as_str().contains(label_filter))
                })
                .collect();
            if let Some(seed) = random_seed {
                seeded_shuffle(&mut tags, seed ^ 0x7777);
            }
            let start = offset.min(tags.len());
            let end = start.saturating_add(limit).min(tags.len());
            let next = (end < tags.len()).then_some(TagCursor {
                source: 0,
                offset: end,
            });
            return Page {
                entries: tags[start..end].to_vec(),
                next,
            };
        }
        if let Some((_, kind)) =
            EXTRA_SYSTEM_ATTRS.iter().find(|(n, _)| *n == type_name)
        {
            let Some(query) = projection_query(&type_name, *kind, label_filter)
            else {
                return Page {
                    entries: Vec::new(),
                    next: None,
                };
            };
            let (rows, has_more) = self.projection_rows_with_seed_paged(
                &query,
                offset,
                limit,
                random_seed,
            );
            let fetched = rows.len();
            let entries = rows
                .into_iter()
                .flatten()
                .filter(|t| {
                    let label = t.label.as_str();
                    !label.is_empty()
                        && label != "NULL"
                        && (label_filter.is_empty()
                            || label.contains(label_filter))
                })
                .collect();
            let next = has_more.then_some(TagCursor {
                source: 0,
                offset: offset.saturating_add(fetched),
            });
            return Page { entries, next };
        }
        let query = tag_glob_query(&type_name, label_filter);
        let (rows, has_more) =
            self.rows_with_seed_paged(&query, offset, limit, random_seed);
        let fetched = rows.len();
        let entries = rows
            .into_iter()
            .filter_map(|row| parse_tag_row(&row))
            .collect();
        let next = has_more.then_some(TagCursor {
            source: 0,
            offset: offset.saturating_add(fetched),
        });
        Page { entries, next }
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

    #[cfg(test)]
    pub fn user_tag_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        self.tag_page_with_seed(true, filter, from, random_seed)
    }

    #[cfg(test)]
    pub fn system_tag_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        self.tag_page_with_seed(false, filter, from, random_seed)
    }

    fn direct_type_entries_for_scope(
        &self,
        scope: TagScope,
        filter: &TagFilter,
        random_seed: Option<u64>,
    ) -> Vec<TypeEntry> {
        let mut seen = BTreeSet::new();
        for name in self.type_names() {
            let role_ok = match scope {
                TagScope::User => is_custom_name(&name),
                TagScope::System => !is_custom_name(&name),
                TagScope::All => true,
            };
            if !role_ok {
                continue;
            }
            let ty = TagType::from(name.as_str());
            if filter.is_empty()
                || filter.classify_type(&ty) != TypeMatch::Indirect
            {
                seen.insert(name);
            }
        }
        if scope.includes_system() {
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
        if scope == TagScope::All {
            entries.sort_by(|a, b| {
                a.match_kind
                    .cmp(&b.match_kind)
                    .then_with(|| {
                        self.type_rank(&b.tag_type)
                            .cmp(&self.type_rank(&a.tag_type))
                    })
                    .then_with(|| {
                        a.tag_type.to_string().cmp(&b.tag_type.to_string())
                    })
            });
            return entries;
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

    fn type_entry_page_for_scope(
        &self,
        scope: TagScope,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypeEntry> {
        let exact_direct =
            self.direct_type_entries_for_scope(scope, filter, random_seed);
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
        let mut entry = self.take_or_init_tag_cache(scope, filter, random_seed);
        if entry.loaded.is_empty() && !entry.is_done() {
            self.advance_tag_query(&mut entry, scope, filter, TAG_PAGE);
        }
        let mut indirect =
            Self::derive_indirect_types(&exact_direct, &entry.loaded);
        let need_total = from.offset.saturating_add(TAG_PAGE);
        while from.offset > 0
            && exact_direct.len() + indirect.len() < need_total
            && !entry.is_done()
        {
            let next_target = entry.loaded.len().saturating_add(TAG_PAGE);
            self.advance_tag_query(&mut entry, scope, filter, next_target);
            indirect =
                Self::derive_indirect_types(&exact_direct, &entry.loaded);
        }
        if scope == TagScope::All && random_seed.is_none() {
            indirect.sort_by(|a, b| {
                self.type_rank(&b.tag_type)
                    .cmp(&self.type_rank(&a.tag_type))
                    .then_with(|| {
                        a.tag_type.to_string().cmp(&b.tag_type.to_string())
                    })
            });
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
    pub fn type_entry_page_with_seed(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypeEntry> {
        self.type_entry_page_for_scope(
            TagScope::from_custom(custom),
            filter,
            from,
            random_seed,
        )
    }

    pub fn all_type_entry_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypeEntry> {
        self.type_entry_page_for_scope(TagScope::All, filter, from, random_seed)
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
