mod filter;
mod samples;
mod tag_query;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::rc::Rc;

use anyhow::{bail, Result};
use ttfm::autocomplete::{resolve_ttql_candidates, TtqlRole};
use ttfm::config::ConfirmMode;
use ttfm::edit::confirm::ConfirmPrompt;
use ttfm::edit::{DataInput, EditOp, EditResponse, QueryType, WriteOptions};
use ttfm::indexing::Indexer;
use ttfm::tag::TagRegistry;
use ttfm::types::{ItemId, Order as SortOrder, Seed};
use ttfm::{
    Item, ItemKind, SearchOptions, SearchResponse, Store, TagType, TypedTag,
};

#[cfg(test)]
pub(in crate::model) use self::filter::parse_tag_row;
#[cfg(test)]
pub use self::filter::Page;
use self::filter::{dedup_tags, dedup_types, scan_tag_partitions};
pub use self::filter::{
    DeleteResult, DeleteSummary, TagCursor, TagFilter, TypeEntry, TypeMatch,
};
#[cfg(test)]
pub(crate) use self::samples::sample_file_bytes;
#[cfg(test)]
use self::samples::{copy_dir_all, sample_template_root, SharedSampleSlot};
use self::samples::{create_temp_root, write_samples, SAMPLE_TAGS};
use self::tag_query::{CachedTagQuery, CrossDictCache};
pub(crate) use super::tags::escape_ttql_quoted;
use super::tags::{
    definition_key, id_query, parse_tag_title, resolve_type_properties,
    tag_text, TypeProperties,
};
pub(in crate::model) use super::tags::{tag_exact_query, tag_glob_query};

pub const PAGE_SIZE: usize = 60;
pub const TAG_PAGE: usize = 20;
const PANEL_LIMIT: usize = 200;
const TAG_CACHE_LIMIT: usize = 8;
const CROSS_PROBE_LIMIT: usize = 100;

struct CachedSearch {
    query: String,
    order: Vec<SortOrder>,
    seed: Seed,
    used_seed: Option<u64>,
    short: bool,
    items: Vec<Item>,
}

impl CachedSearch {
    fn matches(
        &self,
        query: &str,
        order: &[SortOrder],
        seed: Seed,
        short: bool,
    ) -> bool {
        let random = order.iter().any(SortOrder::is_random);
        if random && !matches!(seed, Seed::Value(_)) {
            return false;
        }
        self.query == query
            && self.order == order
            && self.seed == seed
            && self.short == short
    }
}

pub struct Db {
    store: Store,
    registry: TagRegistry,
    owned_root: Option<PathBuf>,
    page_cache: RefCell<Option<CachedSearch>>,
    epoch: Cell<u64>,
    type_names: RefCell<Option<Vec<String>>>,
    tag_partitions: RefCell<Option<BTreeMap<String, usize>>>,
    tag_ranks: RefCell<Option<HashMap<String, i64>>>,
    tag_cache: RefCell<Vec<CachedTagQuery>>,
    cross_dict_cache: RefCell<CrossDictCache>,
    #[cfg(test)]
    tag_query_count: Cell<usize>,
}

fn edit_op<'a>(
    search: &'a str,
    edit: Option<&'a str>,
    query_type: QueryType,
) -> Result<EditOp<'a>> {
    match query_type {
        QueryType::Tag => Ok(EditOp::Tag {
            search_query: search,
            edit_query: edit,
        }),
        QueryType::Untag => match edit {
            Some(tag_query) => Ok(EditOp::Untag {
                search_query: search,
                tag_query,
                tag_condition: None,
            }),
            None => bail!("untag requires a tag query"),
        },
    }
}

impl Db {
    fn open_db_dir(
        db_dir: PathBuf,
        owned_root: Option<PathBuf>,
    ) -> Result<Self> {
        let store = Store::open(db_dir)?;
        let registry = TagRegistry::with_standard();
        let indexer = Indexer::new(&store, &registry);
        indexer.initialize_tables()?;
        // Seeded/builtin defaults stay usable if custom type configs fail.
        let _ = registry.load_type_configs(&store);
        Ok(Self {
            store,
            registry,
            owned_root,
            page_cache: RefCell::new(None),
            epoch: Cell::new(0),
            type_names: RefCell::new(None),
            tag_partitions: RefCell::new(None),
            tag_ranks: RefCell::new(None),
            tag_cache: RefCell::new(Vec::new()),
            cross_dict_cache: RefCell::new(CrossDictCache::default()),
            #[cfg(test)]
            tag_query_count: Cell::new(0),
        })
    }

    pub(self) fn build_sample_root(
        root: &Path,
        owned_root: Option<PathBuf>,
    ) -> Result<Self> {
        let files = root.join("files");
        write_samples(&files)?;
        let db = Self::open_db_dir(root.join("db"), owned_root)?;
        let indexer = Indexer::new(&db.store, &db.registry);
        indexer.run(&[&files], None, false)?;
        for (search, tag) in SAMPLE_TAGS {
            db.seed(search, tag)?;
        }
        Ok(db)
    }

    #[cfg(not(test))]
    pub fn with_samples() -> Result<Self> {
        let root = create_temp_root()?;
        Self::build_sample_root(&root, Some(root.clone()))
    }

    #[cfg(test)]
    pub fn with_samples() -> Result<Self> {
        let root = create_temp_root()?;
        copy_dir_all(&sample_template_root().join("db"), &root.join("db"))?;
        Self::open_db_dir(root.join("db"), Some(root))
    }

    #[cfg(test)]
    pub fn shared_samples() -> Rc<Self> {
        // DuckDB's C++ thread_local BlockAllocatorThreadLocalState can be
        // destroyed before Rust TLS dtors in __call_tls_dtors, causing a UAF
        // in ~BlockAllocator(). owned_root is None so no temp dir needs drop.
        thread_local! {
            static SHARED: SharedSampleSlot = const {
                std::mem::ManuallyDrop::new(RefCell::new(None))
            };
        }
        SHARED.with(|slot| {
            let mut slot = slot.borrow_mut();
            if let Some(db) = slot.as_ref() {
                return Rc::clone(db);
            }
            let db_dir = sample_template_root().join("db");
            let db = Rc::new(
                Self::open_db_dir(db_dir, None)
                    .expect("shared sample db must open"),
            );
            *slot = Some(Rc::clone(&db));
            db
        })
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.get()
    }

    fn invalidate_cache(&self) {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.page_cache.borrow_mut().take();
        self.type_names.borrow_mut().take();
        self.tag_partitions.borrow_mut().take();
        self.tag_ranks.borrow_mut().take();
        self.tag_cache.borrow_mut().clear();
        self.cross_dict_cache.borrow_mut().clear();
    }

    #[cfg(test)]
    pub(crate) fn reset_tag_query_count(&self) {
        self.tag_query_count.set(0);
    }

    #[cfg(test)]
    pub(crate) fn tag_query_count(&self) -> usize {
        self.tag_query_count.get()
    }

    fn count_tag_query(&self) {
        #[cfg(test)]
        self.tag_query_count.set(self.tag_query_count.get() + 1);
    }

    fn refresh_type_configs(&self) {
        // Fall back to existing registered type configs if DB reload fails.
        let _ = self.registry.load_type_configs(&self.store);
    }

    pub fn type_properties(&self, tag_type: &TagType) -> TypeProperties {
        resolve_type_properties(&self.registry, tag_type)
    }

    fn tag_partitions(&self) -> BTreeMap<String, usize> {
        if let Some(cached) = self.tag_partitions.borrow().clone() {
            return cached;
        }
        let counts = scan_tag_partitions(&self.store);
        self.tag_partitions.replace(Some(counts.clone()));
        counts
    }

    pub(in crate::model) fn partition_origins(&self, type_name: &str) -> usize {
        self.tag_partitions().get(type_name).copied().unwrap_or(0)
    }

    /// Return the stored tag definition's rank if known, using a lazy cache.
    pub fn tag_rank(&self, tag: &TypedTag) -> Option<i64> {
        if self.tag_ranks.borrow().is_none() {
            let mut ranks = HashMap::new();
            for item in self.short_hits("tag:*", None) {
                let key = definition_key(&item);
                if let Some(parsed) = parse_tag_title(&key) {
                    ranks.insert(tag_text(&parsed), item.rank);
                }
                ranks.insert(key, item.rank);
            }
            self.tag_ranks.replace(Some(ranks));
        }
        let key = tag_text(tag);
        self.tag_ranks.borrow().as_ref()?.get(&key).copied()
    }

    pub fn all_type_names(&self) -> Vec<String> {
        self.type_names()
    }

    fn type_names(&self) -> Vec<String> {
        if let Some(cached) = self.type_names.borrow().clone() {
            return cached;
        }
        let mut names = self.titles("type:*");
        names.retain(|name| !name.eq_ignore_ascii_case("null"));
        let cached = names.clone();
        self.type_names.replace(Some(cached));
        names
    }

    pub(crate) fn edit_noconfirm(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
    ) -> Result<EditResponse> {
        self.invalidate_cache();
        let op = edit_op(search, edit, query_type)?;
        let res = ttfm::edit::edit_with_io(
            &self.store,
            &self.registry,
            op,
            WriteOptions::noconfirm(),
            &mut Vec::new(),
            &mut std::io::empty(),
            &mut std::io::sink(),
        )?;
        self.refresh_type_configs();
        Ok(res)
    }

    fn seed(&self, search: &str, tag: &str) -> Result<EditResponse> {
        self.edit_noconfirm(search, Some(tag), QueryType::Tag)
    }

    fn slice_page(
        items: &[Item],
        query: &str,
        n: usize,
        offset: usize,
        seed: Option<u64>,
    ) -> SearchResponse {
        let start = offset.min(items.len());
        let end = start.saturating_add(n).min(items.len());
        let has_more = end < items.len();
        let results = items[start..end].to_vec();
        let mut resp = SearchResponse::from_results(
            results, None, has_more, n, offset, query,
        );
        resp.seed = seed;
        resp
    }

    pub fn search(
        &self,
        query: &str,
        options: SearchOptions,
    ) -> Result<SearchResponse> {
        let Some(n) = options.n.filter(|n| *n > 0) else {
            let options = SearchOptions {
                cache: false,
                ..options
            };
            return ttfm::search::search_nowarn(
                &self.store,
                &self.registry,
                query,
                options,
            );
        };
        let hit = self.page_cache.borrow().as_ref().is_some_and(|c| {
            c.matches(query, &options.order, options.seed, options.short)
        });
        if !hit {
            let full_options = SearchOptions {
                n: None,
                offset: None,
                cid: None,
                cache: false,
                ..options.clone()
            };
            let full = ttfm::search::search_nowarn(
                &self.store,
                &self.registry,
                query,
                full_options,
            )?;
            self.page_cache.replace(Some(CachedSearch {
                query: query.to_string(),
                order: options.order.clone(),
                seed: options.seed,
                used_seed: full.seed,
                short: options.short,
                items: full.results,
            }));
        }
        let offset = options.offset.unwrap_or(0);
        let cache = self.page_cache.borrow();
        let cached = cache.as_ref().expect("page_cache was just populated");
        Ok(Self::slice_page(
            &cached.items,
            query,
            n,
            offset,
            cached.used_seed,
        ))
    }

    pub fn items(&self, query: &str) -> Result<Vec<Item>> {
        Ok(self.search(query, SearchOptions::default())?.results)
    }

    pub fn edit(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.edit_with_options(
            search,
            edit,
            query_type,
            WriteOptions::interactive().on_confirm(ConfirmMode::Always),
            prompt,
        )
    }

    pub fn edit_with_options(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.invalidate_cache();
        let op = edit_op(search, edit, query_type)?;
        let res = ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            op,
            options,
            &mut Vec::new(),
            prompt,
        )?;
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn edit_with_data_input(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
        input: &mut dyn DataInput,
    ) -> Result<EditResponse> {
        self.invalidate_cache();
        let op = edit_op(search, edit, query_type)?;
        let res = ttfm::edit::edit_with_input(
            &self.store,
            &self.registry,
            op,
            options,
            &mut Vec::new(),
            prompt,
            input,
        )?;
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn replace(
        &self,
        old: &str,
        new: &str,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.invalidate_cache();
        let res = ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            EditOp::Replace { old, new },
            WriteOptions::interactive().on_confirm(ConfirmMode::Always),
            &mut Vec::new(),
            prompt,
        )?;
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn decal_with_options(
        &self,
        from: &str,
        type_query: &str,
        to: &str,
        options: WriteOptions,
        prompt: &mut dyn ConfirmPrompt,
    ) -> Result<EditResponse> {
        self.invalidate_cache();
        let res = ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            EditOp::Decal {
                from,
                type_query,
                to,
            },
            options,
            &mut Vec::new(),
            prompt,
        )?;
        self.refresh_type_configs();
        Ok(res)
    }

    pub fn panel_candidates(&self, text: &str) -> Vec<String> {
        self.completions(text, TtqlRole::Search, PANEL_LIMIT)
    }

    pub fn operand_candidates(&self, text: &str) -> Vec<String> {
        let found = self.panel_candidates(text);
        if !text.trim().is_empty() {
            return found;
        }
        let user = self
            .user_tag_page(&TagFilter::default(), TagCursor::default())
            .entries;
        user.iter().map(tag_text).chain(found).collect()
    }

    fn completions(
        &self,
        text: &str,
        role: TtqlRole,
        limit: usize,
    ) -> Vec<String> {
        let found = resolve_ttql_candidates(
            &self.store,
            &self.registry,
            text,
            role,
            0,
            limit,
        );
        let completed = found.iter().map(|candidate| {
            let (start, end) = candidate.span;
            let raw = candidate.raw.trim_end();
            format!("{}{raw}{}", &text[..start], &text[end..])
        });
        completed.collect()
    }

    fn short_hits(&self, query: &str, limit: Option<usize>) -> Vec<Item> {
        let options = SearchOptions {
            n: limit,
            cache: false,
            short: true,
            ..SearchOptions::default()
        };
        let found = ttfm::search::search_nowarn(
            &self.store,
            &self.registry,
            query,
            options,
        );
        // Non-fatal listing query for side panels; failed searches show empty.
        found.map(|res| res.results).unwrap_or_default()
    }

    // The side panes only list tags, so a failed listing shows them empty.
    fn titles(&self, query: &str) -> Vec<String> {
        self.short_hits(query, None)
            .iter()
            .map(definition_key)
            .collect()
    }

    fn short_page_options(
        offset: usize,
        random_seed: Option<u64>,
    ) -> SearchOptions {
        let (order, seed) = match random_seed {
            Some(s) => (vec![SortOrder::random()], Seed::Value(s)),
            None => (Vec::new(), Seed::Default),
        };
        SearchOptions {
            n: Some(TAG_PAGE),
            offset: Some(offset),
            cache: false,
            order,
            seed,
            short: true,
            ..SearchOptions::default()
        }
    }

    // The side pane only list these rows, so a failed listing shows no rows.
    fn rows_with_seed(
        &self,
        query: &str,
        offset: usize,
        random_seed: Option<u64>,
    ) -> (Vec<String>, bool) {
        self.count_tag_query();
        let options = Self::short_page_options(offset, random_seed);
        let found = ttfm::search::search_nowarn(
            &self.store,
            &self.registry,
            query,
            options,
        );
        let Ok(found) = found else {
            return (Vec::new(), false);
        };
        let titles = found.results.iter().map(definition_key).collect();
        (titles, found.has_more)
    }

    fn projection_rows_with_seed(
        &self,
        query: &str,
        offset: usize,
        random_seed: Option<u64>,
    ) -> (Vec<Option<TypedTag>>, bool) {
        self.count_tag_query();
        let options = Self::short_page_options(offset, random_seed);
        let found = ttfm::search::search_nowarn(
            &self.store,
            &self.registry,
            query,
            options,
        );
        let Ok(found) = found else {
            return (Vec::new(), false);
        };
        let tags = found
            .results
            .iter()
            .map(|item| item.representative.tags.first().cloned())
            .collect();
        (tags, found.has_more)
    }

    fn projection_rows(
        &self,
        query: &str,
        offset: usize,
    ) -> (Vec<Option<TypedTag>>, bool) {
        self.projection_rows_with_seed(query, offset, None)
    }

    pub fn create_type(&self, tag_type: &TagType) -> Result<bool> {
        if self.knows_type(tag_type) {
            return Ok(false);
        }
        self.invalidate_cache();
        let name = tag_type.to_string();
        let id = ttfm::add_item(&self.store, &self.registry, "type", &name)?;
        ttfm::rank::set_rank_by_id(
            &self.store,
            &self.registry,
            id,
            ItemKind::Type,
            super::rank_adjust::CREATED_ITEM_RANK,
        )?;
        self.refresh_type_configs();
        Ok(true)
    }

    pub fn create_tag(&self, tag: &TypedTag) -> Result<bool> {
        if self.is_defined(tag) {
            return Ok(false);
        }
        self.invalidate_cache();
        let content = tag.to_string();
        let id = ttfm::add_item(&self.store, &self.registry, "tag", &content)?;
        ttfm::rank::set_rank_by_id(
            &self.store,
            &self.registry,
            id,
            ItemKind::Tag,
            super::rank_adjust::CREATED_ITEM_RANK,
        )?;
        Ok(true)
    }

    /// Count stored items and tag definitions affected by deleting `tags`.
    pub fn plan_delete_tags(&self, tags: &[TypedTag]) -> Result<DeleteSummary> {
        let unique = dedup_tags(tags)?;
        let mut item_ids = HashSet::new();
        let mut stored_tag_defs = 0;
        for tag in &unique {
            for item in self.items(&tag_text(tag))? {
                if item.id.is_stored() {
                    item_ids.insert(item.id);
                }
            }
            if self
                .find_tag_item(tag)
                .is_some_and(|item| item.id.is_stored())
            {
                stored_tag_defs += 1;
            }
        }
        Ok(DeleteSummary {
            affected_items: item_ids.len(),
            stored_tag_defs,
            stored_type_defs: 0,
        })
    }

    /// Untag `tags` from all matching items and delete stored tag definitions.
    pub fn delete_library_tags(
        &self,
        tags: &[TypedTag],
    ) -> Result<DeleteResult> {
        let unique = dedup_tags(tags)?;
        let mut out = DeleteResult::default();
        for tag in &unique {
            let expr = tag_text(tag);
            if !self.items(&expr)?.is_empty() {
                let res =
                    self.edit_noconfirm(&expr, Some(&expr), QueryType::Untag)?;
                out.untagged_items += res.updated + res.deleted;
            }
            if self
                .find_tag_item(tag)
                .is_some_and(|item| item.id.is_stored())
            {
                let def_q = tag_exact_query(tag);
                let res = self.edit_noconfirm(
                    &def_q,
                    Some("item_id:"),
                    QueryType::Untag,
                )?;
                out.deleted_defs += res.deleted;
            }
        }
        Ok(out)
    }

    /// Count items, tag defs, and type defs affected by deleting `types`.
    pub fn plan_delete_types(
        &self,
        types: &[TagType],
    ) -> Result<DeleteSummary> {
        let unique = dedup_types(types)?;
        let mut item_ids = HashSet::new();
        let mut stored_tag_defs = 0;
        let mut stored_type_defs = 0;
        for tag_type in &unique {
            let name = tag_type.to_string();
            for item in self.items(&format!("{name}:*"))? {
                if item.id.is_stored() {
                    item_ids.insert(item.id);
                }
            }
            for item in self.items(&tag_glob_query(&name, ""))? {
                if item.item_kind == ItemKind::Tag && item.id.is_stored() {
                    stored_tag_defs += 1;
                }
            }
            if self
                .find_type_item(tag_type)
                .is_some_and(|item| item.id.is_stored())
            {
                stored_type_defs += 1;
            }
        }
        Ok(DeleteSummary {
            affected_items: item_ids.len(),
            stored_tag_defs,
            stored_type_defs,
        })
    }

    /// Untag `types` from all items and remove stored tag & type definitions.
    pub fn delete_library_types(
        &self,
        types: &[TagType],
    ) -> Result<DeleteResult> {
        let unique = dedup_types(types)?;
        let mut out = DeleteResult::default();
        for tag_type in &unique {
            let name = tag_type.to_string();
            let attached_q = format!("{name}:*");
            if !self.items(&attached_q)?.is_empty() {
                let res = self.edit_noconfirm(
                    &attached_q,
                    Some(&format!("{name}:")),
                    QueryType::Untag,
                )?;
                out.untagged_items += res.updated + res.deleted;
            }
            let tag_defs_q = tag_glob_query(&name, "");
            let has_tag_defs = self
                .items(&tag_defs_q)?
                .iter()
                .any(|i| i.item_kind == ItemKind::Tag && i.id.is_stored());
            if has_tag_defs {
                let res = self.edit_noconfirm(
                    &tag_defs_q,
                    Some("item_id:"),
                    QueryType::Untag,
                )?;
                out.deleted_defs += res.deleted;
            }
            if self
                .find_type_item(tag_type)
                .is_some_and(|item| item.id.is_stored())
            {
                let res = self.edit_noconfirm(
                    &format!("type:{name}"),
                    Some("item_id:"),
                    QueryType::Untag,
                )?;
                out.deleted_defs += res.deleted;
            }
        }
        Ok(out)
    }

    /// Untag `tags` from selected `ids` while preserving library definitions.
    pub fn untag_items_tags(
        &self,
        ids: &[ItemId],
        tags: &[TypedTag],
    ) -> Result<usize> {
        let unique = dedup_tags(tags)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let search = id_query(ids);
        let edit = unique.iter().map(tag_text).collect::<Vec<_>>().join(" ");
        let res =
            self.edit_noconfirm(&search, Some(&edit), QueryType::Untag)?;
        Ok(res.updated + res.deleted)
    }

    /// Untag all tags of `types` from selected `ids` while keeping defs.
    pub fn untag_items_types(
        &self,
        ids: &[ItemId],
        types: &[TagType],
    ) -> Result<usize> {
        let unique = dedup_types(types)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let search = id_query(ids);
        let edit = unique
            .iter()
            .map(|ty| format!("{ty}:"))
            .collect::<Vec<_>>()
            .join(" ");
        let res =
            self.edit_noconfirm(&search, Some(&edit), QueryType::Untag)?;
        Ok(res.updated + res.deleted)
    }

    pub fn register(&self, paths: &[PathBuf]) -> Result<Vec<ItemId>> {
        self.invalidate_cache();
        Indexer::new(&self.store, &self.registry).run(paths, None, false)?;
        self.ids_of(paths)
    }

    pub fn ids_of(&self, paths: &[PathBuf]) -> Result<Vec<ItemId>> {
        let mut ids = Vec::new();
        for path in paths {
            let escaped = escape_ttql_quoted(&path.to_string_lossy(), false);
            let query = format!("path:\"{escaped}\"");
            ids.extend(self.items(&query)?.first().map(|item| item.id));
        }
        Ok(ids)
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        let Some(root) = self.owned_root.as_ref() else {
            return;
        };
        if let Err(error) = std::fs::remove_dir_all(root) {
            eprintln!("sample data left at {}: {error}", root.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use ttfm::{ItemKind, TagType};

    use super::samples::{sample_file_bytes, SharedSampleSlot};
    use super::Db;
    use crate::model::tags::parse_tag;

    #[test]
    fn shared_samples_tls_slot_has_no_destructor() {
        assert!(!std::mem::needs_drop::<SharedSampleSlot>());
    }

    #[test]
    fn with_samples_isolates_copies_and_shared_samples_reuses_instance() {
        let a = Db::with_samples().unwrap();
        let b = Db::with_samples().unwrap();
        let seeded = parse_tag("project:selector").unwrap();
        assert!(a.knows_tag(&seeded));
        assert!(b.knows_tag(&seeded));

        let iso_mood = TagType::from("iso_mood");
        let iso_tag = parse_tag("project:iso_only").unwrap();
        assert!(a.create_type(&iso_mood).unwrap());
        assert!(a.create_tag(&iso_tag).unwrap());
        assert!(a.knows_type(&iso_mood));
        assert!(a.knows_tag(&iso_tag));
        assert!(!b.knows_type(&iso_mood));
        assert!(!b.knows_tag(&iso_tag));

        let s1 = Db::shared_samples();
        let s2 = Db::shared_samples();
        assert!(Rc::ptr_eq(&s1, &s2));
        assert!(s1.knows_tag(&seeded));
    }

    #[test]
    fn find_tag_item_and_find_type_item_return_full_items() {
        let db = Db::with_samples().unwrap();
        let proj = parse_tag("project:selector").unwrap();
        assert!(db.find_tag_item(&proj).is_none());

        let beta = parse_tag("project:beta").unwrap();
        assert!(db.create_tag(&beta).unwrap());
        let found = db.find_tag_item(&beta).unwrap();
        assert_eq!(found.item_kind, ItemKind::Tag);
        assert!(found.id.is_stored());
        assert_eq!(db.tag_rank(&beta), Some(found.rank));

        let missing = parse_tag("project:does_not_exist").unwrap();
        assert!(db.find_tag_item(&missing).is_none());
        assert!(db.tag_rank(&missing).is_none());

        let mood = TagType::from("mood");
        assert!(db.find_type_item(&mood).is_none());
        assert!(db.create_type(&mood).unwrap());
        let found_type = db.find_type_item(&mood).unwrap();
        assert_eq!(found_type.item_kind, ItemKind::Type);
        assert!(found_type.id.is_stored());
    }

    #[test]
    fn sample_file_bytes_produce_valid_png_jpg_and_multiline_text() {
        let png = sample_file_bytes("photos/cat.png");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        let jpg = sample_file_bytes("photos/sea.jpg");
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(jpg.ends_with(&[0xFF, 0xD9]));

        let readme = sample_file_bytes("selector/README.md");
        let text = std::str::from_utf8(&readme).unwrap();
        assert!(text.lines().count() >= 10);
        assert!(text.contains("TTFM Selector"));

        crate::on_gtk_thread(move || {
            use relm4::gtk::prelude::*;
            use relm4::gtk::{gdk, gio};

            let dir = crate::test_support::TempHome::new("sample-img-decode");
            let png_path = dir.join("cat.png");
            let jpg_path = dir.join("sea.jpg");
            std::fs::write(&png_path, png).unwrap();
            std::fs::write(&jpg_path, jpg).unwrap();

            let png_tex =
                gdk::Texture::from_file(&gio::File::for_path(&png_path))
                    .expect("sample PNG must decode");
            assert_eq!((png_tex.width(), png_tex.height()), (128, 96));

            let jpg_tex =
                gdk::Texture::from_file(&gio::File::for_path(&jpg_path))
                    .expect("sample JPEG must decode");
            assert_eq!((jpg_tex.width(), jpg_tex.height()), (128, 96));

            let pano_path = dir.join("panorama.jpg");
            let tower_path = dir.join("tower.jpg");
            std::fs::write(
                &pano_path,
                sample_file_bytes("photos/panorama.jpg"),
            )
            .unwrap();
            std::fs::write(&tower_path, sample_file_bytes("photos/tower.jpg"))
                .unwrap();
            let pano_tex =
                gdk::Texture::from_file(&gio::File::for_path(&pano_path))
                    .expect("sample panorama JPEG must decode");
            assert_eq!((pano_tex.width(), pano_tex.height()), (4000, 1200));
            let tower_tex =
                gdk::Texture::from_file(&gio::File::for_path(&tower_path))
                    .expect("sample tower JPEG must decode");
            assert_eq!((tower_tex.width(), tower_tex.height()), (1200, 4000));
        });
    }
}
