mod edit;
mod samples;
mod tag_query;
mod tag_sources;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::rc::Rc;

use anyhow::{bail, Result};
use ttfm::autocomplete::{resolve_ttql_candidates, TtqlRole};
use ttfm::edit::{EditOp, QueryType};
use ttfm::indexing::Indexer;
use ttfm::tag::TagRegistry;
use ttfm::types::{ItemId, Order as SortOrder, Origin, SType, Seed};
use ttfm::{
    Item, ItemKind, SearchOptions, SearchResponse, Store, TagType, TypedTag,
};

pub use self::edit::{DeleteResult, DeleteSummary};
#[cfg(test)]
pub(crate) use self::samples::sample_file_bytes;
#[cfg(test)]
use self::samples::{copy_dir_all, sample_template_root, SharedSampleSlot};
use self::samples::{create_temp_root, write_samples, SAMPLE_TAGS};
use self::tag_query::{CachedTagQuery, CrossDictCache};
pub use self::tag_query::{Page, TagCursor, TagFilter, TypeEntry, TypeMatch};
#[cfg(test)]
pub(crate) use self::tag_sources::parse_tag_row;
use super::tags::{definition_key, id_query, parse_tag_title, tag_text};
#[cfg(test)]
pub(crate) use super::tags::{
    escape_ttql_quoted, tag_exact_query, tag_glob_query,
};
use super::{QueryCompleter, TagCatalog};
use crate::domain::tags::{resolve_type_properties, TypeProperties};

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
    type_items: RefCell<Option<Vec<Item>>>,
    type_ranks: RefCell<Option<HashMap<String, i64>>>,
    tag_partitions: RefCell<Option<BTreeMap<String, usize>>>,
    tag_ranks: RefCell<Option<HashMap<String, (i64, bool)>>>,
    tag_cache: RefCell<Vec<CachedTagQuery>>,
    cross_dict_cache: RefCell<CrossDictCache>,
    indexed_dirs_cache: RefCell<Option<Vec<PathBuf>>>,
    #[cfg(test)]
    tag_query_count: Cell<usize>,
    #[cfg(test)]
    search_query_count: Cell<usize>,
    #[cfg(test)]
    write_query_count: Cell<usize>,
    #[cfg(test)]
    read_only: bool,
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
            type_items: RefCell::new(None),
            type_ranks: RefCell::new(None),
            tag_partitions: RefCell::new(None),
            tag_ranks: RefCell::new(None),
            tag_cache: RefCell::new(Vec::new()),
            cross_dict_cache: RefCell::new(CrossDictCache::default()),
            indexed_dirs_cache: RefCell::new(None),
            #[cfg(test)]
            tag_query_count: Cell::new(0),
            #[cfg(test)]
            search_query_count: Cell::new(0),
            #[cfg(test)]
            write_query_count: Cell::new(0),
            #[cfg(test)]
            read_only: false,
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
        db.promote_seeded_custom_ranks()?;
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
            let mut inner = Self::open_db_dir(db_dir, None)
                .expect("shared sample db must open");
            inner.read_only = true;
            let db = Rc::new(inner);
            *slot = Some(Rc::clone(&db));
            db
        })
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.get()
    }

    pub(self) fn assert_writable(&self) {
        #[cfg(test)]
        assert!(
            !self.read_only,
            "attempted to mutate Db::shared_samples(); use Db::with_samples()"
        );
    }

    fn invalidate_cache(&self) {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.page_cache.borrow_mut().take();
        self.type_names.borrow_mut().take();
        self.type_items.borrow_mut().take();
        self.type_ranks.borrow_mut().take();
        self.tag_partitions.borrow_mut().take();
        self.tag_ranks.borrow_mut().take();
        self.tag_cache.borrow_mut().clear();
        self.cross_dict_cache.borrow_mut().clear();
        self.indexed_dirs_cache.borrow_mut().take();
    }

    pub(super) fn invalidate_items_cache(&self) {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.page_cache.borrow_mut().take();
    }

    pub(crate) fn invalidate_tag_partitions(&self) {
        self.tag_partitions.borrow_mut().take();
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

    #[cfg(test)]
    pub(crate) fn reset_search_query_count(&self) {
        self.search_query_count.set(0);
    }

    #[cfg(test)]
    pub(crate) fn search_query_count(&self) -> usize {
        self.search_query_count.get()
    }

    fn count_search_query(&self) {
        #[cfg(test)]
        self.search_query_count
            .set(self.search_query_count.get() + 1);
    }

    #[cfg(test)]
    pub(crate) fn reset_write_query_count(&self) {
        self.write_query_count.set(0);
    }

    #[cfg(test)]
    pub(crate) fn write_query_count(&self) -> usize {
        self.write_query_count.get()
    }

    pub(super) fn count_write_query(&self) {
        #[cfg(test)]
        self.write_query_count.set(self.write_query_count.get() + 1);
    }

    fn refresh_type_configs(&self) {
        // Fall back to existing registered type configs if DB reload fails.
        let _ = self.registry.load_type_configs(&self.store);
    }

    pub fn type_properties(&self, tag_type: &TagType) -> TypeProperties {
        resolve_type_properties(&self.registry, tag_type)
    }

    pub fn indexed_dirs(&self) -> Vec<PathBuf> {
        if let Some(cached) = self.indexed_dirs_cache.borrow().clone() {
            return cached;
        }
        let mut dirs = Vec::new();
        let mut seen = std::collections::HashSet::new();
        // Best-effort lookup: dir autocomplete simply omits dirs on error.
        let found_dirs = self.items("is_dir:true").unwrap_or_default();
        for item in found_dirs {
            if let Some(p) = super::tags::item_path(&item) {
                if seen.insert(p.clone()) {
                    dirs.push(p);
                }
            }
        }
        // Include parent dirs of indexed files in case dir items are absent.
        let files = self.items("parentdir:*").unwrap_or_default();
        for item in files {
            let parent = super::tags::parentdir(&item);
            if !parent.is_empty() {
                let p = PathBuf::from(parent);
                if seen.insert(p.clone()) {
                    dirs.push(p);
                }
            }
        }
        self.indexed_dirs_cache.replace(Some(dirs.clone()));
        dirs
    }

    pub fn is_dir_indexed(&self, dir: &Path) -> bool {
        let mut anchor = dir;
        while !anchor.exists() {
            let Some(parent) = anchor.parent() else {
                return false;
            };
            if parent == anchor || parent.as_os_str().is_empty() {
                return false;
            }
            anchor = parent;
        }
        let abs = std::path::absolute(anchor)
            .unwrap_or_else(|_| anchor.to_path_buf());
        let canon = std::fs::canonicalize(&abs).unwrap_or(abs);
        // Fall back to false if lookup fails so user receives the warning.
        self.ids_of(&[canon])
            .map(|ids| !ids.is_empty())
            .unwrap_or(false)
    }

    fn ensure_tag_partitions_loaded(&self) {
        if self.tag_partitions.borrow().is_some() {
            return;
        }
        let counts = scan_tag_partitions(&self.store);
        self.tag_partitions.replace(Some(counts));
    }

    pub(crate) fn partition_origins(&self, type_name: &str) -> usize {
        self.ensure_tag_partitions_loaded();
        self.tag_partitions
            .borrow()
            .as_ref()
            .and_then(|map| map.get(type_name).copied())
            .unwrap_or(0)
    }

    fn ensure_tag_ranks_loaded(&self) {
        if self.tag_ranks.borrow().is_some() {
            return;
        }
        let mut ranks = HashMap::new();
        for item in self.short_hits("tag:*", None) {
            let stored_def =
                item.item_kind == ItemKind::Tag && item.id.is_stored();
            let entry = (item.rank, stored_def);
            let key = definition_key(&item);
            if let Some(parsed) = parse_tag_title(&key) {
                ranks.insert(tag_text(&parsed), entry);
            }
            ranks.insert(key, entry);
        }
        self.tag_ranks.replace(Some(ranks));
    }

    /// Return the stored tag definition's rank if known, using a lazy cache.
    pub fn tag_rank(&self, tag: &TypedTag) -> Option<i64> {
        self.ensure_tag_ranks_loaded();
        let key = tag_text(tag);
        self.tag_ranks
            .borrow()
            .as_ref()?
            .get(&key)
            .map(|(rank, _)| *rank)
    }

    /// Return true if `tag` is already present in the cached tag catalog.
    pub(crate) fn is_known_tag_cached(&self, tag: &TypedTag) -> bool {
        self.ensure_tag_ranks_loaded();
        let key = tag_text(tag);
        self.tag_ranks
            .borrow()
            .as_ref()
            .is_some_and(|map| map.contains_key(&key))
    }

    /// Return true if `tag` has a stored `ItemKind::Tag` definition (cached).
    pub(crate) fn is_stored_tag_def_cached(&self, tag: &TypedTag) -> bool {
        self.ensure_tag_ranks_loaded();
        let key = tag_text(tag);
        self.tag_ranks
            .borrow()
            .as_ref()
            .and_then(|map| map.get(&key))
            .is_some_and(|(_, stored_def)| *stored_def)
    }

    /// Return the stored type definition's rank in `1r = 1000` units.
    pub fn type_rank(&self, kind: &TagType) -> i64 {
        if self.type_ranks.borrow().is_none() {
            // Definitions table may be absent before indexing; default empty.
            let map =
                ttfm::rank::get_type_ranks(&self.store).unwrap_or_default();
            self.type_ranks.replace(Some(map));
        }
        let key = kind.to_string();
        if let Some(rank) = self
            .type_ranks
            .borrow()
            .as_ref()
            .and_then(|map| map.get(&key).copied())
        {
            return rank;
        }
        ttfm::rank::get_rank_by_name(&self.registry, &key)
            .saturating_mul(super::rank_adjust::RANK_UNIT)
    }

    fn ensure_type_names_loaded(&self) {
        if self.type_names.borrow().is_some() {
            return;
        }
        let mut names = self.titles("type:*");
        names.retain(|name| !name.eq_ignore_ascii_case("null"));
        self.type_names.replace(Some(names));
    }

    pub fn all_type_names(&self) -> Vec<String> {
        self.type_names()
    }

    fn type_names(&self) -> Vec<String> {
        self.ensure_type_names_loaded();
        self.type_names.borrow().clone().unwrap_or_default()
    }

    pub(super) fn contains_type_name(&self, name: &str) -> bool {
        self.ensure_type_names_loaded();
        self.type_names
            .borrow()
            .as_ref()
            .is_some_and(|names| names.iter().any(|n| n == name))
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

    pub(super) fn find_in_type_items_cached(&self, name: &str) -> Option<Item> {
        if self.type_items.borrow().is_none() {
            let found = self.items("type:*").ok()?;
            self.type_items.replace(Some(found));
        }
        let guard = self.type_items.borrow();
        let found = guard.as_ref()?;
        let mut fallback: Option<&Item> = None;
        for item in found {
            if item.item_kind != ItemKind::Type || definition_key(item) != name
            {
                continue;
            }
            if item.id.is_stored() {
                return Some(item.clone());
            }
            if fallback.is_none() {
                fallback = Some(item);
            }
        }
        fallback.cloned()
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
            self.count_search_query();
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
            self.count_search_query();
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

    pub fn all_items_with_order(
        &self,
        query: &str,
        order: Vec<SortOrder>,
    ) -> Result<Vec<Item>> {
        if let Some(cached) = self.page_cache.borrow().as_ref() {
            if cached.matches(query, &order, Seed::Default, false) {
                return Ok(cached.items.clone());
            }
        }
        Ok(self
            .search(
                query,
                SearchOptions {
                    order,
                    ..Default::default()
                },
            )?
            .results)
    }

    pub fn items(&self, query: &str) -> Result<Vec<Item>> {
        self.all_items_with_order(query, Vec::new())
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
        limit: usize,
        random_seed: Option<u64>,
        rank_desc: bool,
    ) -> SearchOptions {
        let (order, seed) = match random_seed {
            Some(s) => (vec![SortOrder::random()], Seed::Value(s)),
            None if rank_desc => {
                (vec![SortOrder::desc(SType::Rank)], Seed::Default)
            }
            None => (Vec::new(), Seed::Default),
        };
        SearchOptions {
            n: Some(limit),
            offset: Some(offset),
            cache: false,
            order,
            seed,
            short: true,
            ..SearchOptions::default()
        }
    }

    fn rows_with_seed_paged(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
        random_seed: Option<u64>,
    ) -> (Vec<String>, bool) {
        self.count_tag_query();
        let rank_desc = query.contains('*');
        let options =
            Self::short_page_options(offset, limit, random_seed, rank_desc);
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

    // The side pane only list these rows, so a failed listing shows no rows.
    fn rows_with_seed(
        &self,
        query: &str,
        offset: usize,
        random_seed: Option<u64>,
    ) -> (Vec<String>, bool) {
        self.rows_with_seed_paged(query, offset, TAG_PAGE, random_seed)
    }

    fn projection_rows_with_seed_paged(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
        random_seed: Option<u64>,
    ) -> (Vec<Option<TypedTag>>, bool) {
        self.count_tag_query();
        let options =
            Self::short_page_options(offset, limit, random_seed, false);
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

    fn projection_rows_with_seed(
        &self,
        query: &str,
        offset: usize,
        random_seed: Option<u64>,
    ) -> (Vec<Option<TypedTag>>, bool) {
        self.projection_rows_with_seed_paged(
            query,
            offset,
            TAG_PAGE,
            random_seed,
        )
    }

    fn projection_rows(
        &self,
        query: &str,
        offset: usize,
    ) -> (Vec<Option<TypedTag>>, bool) {
        self.projection_rows_with_seed(query, offset, None)
    }
}

impl QueryCompleter for Db {
    fn panel_candidates(&self, query: &str) -> Vec<String> {
        Db::panel_candidates(self, query)
    }

    fn operand_candidates(&self, query: &str) -> Vec<String> {
        Db::operand_candidates(self, query)
    }
}

impl TagCatalog for Db {
    fn all_type_names(&self) -> Vec<String> {
        Db::all_type_names(self)
    }

    fn tag_rank(&self, tag: &TypedTag) -> Option<i64> {
        Db::tag_rank(self, tag)
    }

    fn type_rank(&self, kind: &TagType) -> i64 {
        Db::type_rank(self, kind)
    }

    fn knows_tag(&self, tag: &TypedTag) -> bool {
        Db::knows_tag(self, tag)
    }

    fn knows_type(&self, kind: &TagType) -> bool {
        Db::knows_type(self, kind)
    }

    fn all_type_entry_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypeEntry> {
        Db::all_type_entry_page_with_seed(self, filter, from, random_seed)
    }

    fn all_tag_page_with_seed(
        &self,
        filter: &TagFilter,
        from: TagCursor,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        Db::all_tag_page_with_seed(self, filter, from, random_seed)
    }

    fn tags_for_type_page_with_seed(
        &self,
        tag_type: &TagType,
        filter: &TagFilter,
        offset: usize,
        limit: usize,
        random_seed: Option<u64>,
    ) -> Page<TypedTag> {
        Db::tags_for_type_page_with_seed(
            self,
            tag_type,
            filter,
            offset,
            limit,
            random_seed,
        )
    }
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

fn scan_tag_partitions(store: &Store) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for origin in valid_origins(store) {
        let dir = store.tags_origin_dir(origin);
        collect_origin_types(&dir, &mut counts);
    }
    counts
}

const ID_QUERY_CHUNK: usize = 50;

pub(crate) fn fetch_items_by_ids(db: &Db, ids: &[ItemId]) -> Result<Vec<Item>> {
    let stored: Vec<ItemId> =
        ids.iter().copied().filter(|id| id.is_stored()).collect();
    let mut out = Vec::with_capacity(stored.len());
    for chunk in stored.chunks(ID_QUERY_CHUNK) {
        out.extend(db.items(&id_query(chunk))?);
    }
    Ok(out)
}

pub(crate) fn refresh_focus_items_from(
    db: &Db,
    focus_items: &[Item],
    fresh_items: &[Item],
) -> (Vec<ItemId>, Vec<Item>) {
    let missing_ids: Vec<ItemId> = focus_items
        .iter()
        .filter(|item| {
            !matches!(item.item_kind, ItemKind::Tag | ItemKind::Type)
                && item.id.is_stored()
                && !fresh_items.iter().any(|f| f.id == item.id)
        })
        .map(|item| item.id)
        .collect();
    let batch = if missing_ids.is_empty() {
        Ok(Vec::new())
    } else {
        fetch_items_by_ids(db, &missing_ids)
    };
    let refreshed: Vec<Item> = focus_items
        .iter()
        .filter_map(|item| match item.item_kind {
            ItemKind::Tag => parse_tag_title(&definition_key(item))
                .and_then(|tag| db.find_tag_item(&tag))
                .or_else(|| Some(item.clone())),
            ItemKind::Type => db
                .find_type_item(&TagType::from(definition_key(item)))
                .or_else(|| Some(item.clone())),
            _ if item.id.is_stored() => fresh_items
                .iter()
                .find(|f| f.id == item.id)
                .cloned()
                .or_else(|| match &batch {
                    Ok(found) => {
                        found.iter().find(|f| f.id == item.id).cloned()
                    }
                    Err(_) => Some(item.clone()),
                }),
            _ => Some(item.clone()),
        })
        .collect();
    let stored_ids = refreshed
        .iter()
        .filter(|item| item.id.is_stored())
        .map(|item| item.id)
        .collect();
    (stored_ids, refreshed)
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
mod tests;
