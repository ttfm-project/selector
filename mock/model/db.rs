mod edit;
mod filter;
mod samples;
mod tag_query;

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
use ttfm::types::{Order as SortOrder, Seed};
use ttfm::{Item, SearchOptions, SearchResponse, Store, TagType, TypedTag};

#[cfg(test)]
pub(in crate::model) use self::filter::parse_tag_row;
use self::filter::scan_tag_partitions;
#[cfg(test)]
pub use self::filter::Page;
pub use self::filter::{
    DeleteResult, DeleteSummary, TagCursor, TagFilter, TypeEntry, TypeMatch,
};
#[cfg(test)]
pub(crate) use self::samples::sample_file_bytes;
#[cfg(test)]
use self::samples::{copy_dir_all, sample_template_root, SharedSampleSlot};
use self::samples::{create_temp_root, write_samples, SAMPLE_TAGS};
use self::tag_query::{CachedTagQuery, CrossDictCache};
#[cfg(test)]
pub(crate) use super::tags::escape_ttql_quoted;
use super::tags::{
    definition_key, parse_tag_title, resolve_type_properties, tag_text,
    TypeProperties,
};
#[cfg(test)]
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
            tag_partitions: RefCell::new(None),
            tag_ranks: RefCell::new(None),
            tag_cache: RefCell::new(Vec::new()),
            cross_dict_cache: RefCell::new(CrossDictCache::default()),
            #[cfg(test)]
            tag_query_count: Cell::new(0),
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
