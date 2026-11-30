use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::sync::OnceLock;

use anyhow::Result;
use ttfm::autocomplete::{resolve_ttql_candidates, TtqlRole};
use ttfm::config::ConfirmMode;
use ttfm::edit::confirm::ConfirmPrompt;
use ttfm::edit::{EditResponse, QueryType, WriteOptions};
use ttfm::indexing::Indexer;
use ttfm::tag::TagRegistry;
use ttfm::types::{ItemId, Order as SortOrder, Origin};
use ttfm::{
    Item, ItemKind, SearchOptions, SearchResponse, Store, TagType, TypedTag,
};

use super::tags::{item_title, parse_tag, tag_text};

pub const PAGE_SIZE: usize = 60;
pub const TAG_PAGE: usize = 20;
const PANEL_LIMIT: usize = 200;
const SAMPLE_FILES: &[&str] = &[
    "selector/src/main.rs",
    "selector/src/ui.rs",
    "selector/README.md",
    "selector/Cargo.toml",
    "docs/design.md",
    "docs/meeting.txt",
    "photos/cat.png",
    "photos/sea.jpg",
];
const SAMPLE_TAGS: &[(&str, &str)] = &[
    ("parentdir:*files/selector*", "project:selector"),
    ("name:main.rs", "status:todo"),
    ("name:README.md | name:design.md", "status:done"),
    ("extension:png | extension:jpg", "album:holiday"),
];
const SAMPLE_NOTES: usize = 120;

static NEXT_ROOT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagCursor {
    source: usize,
    offset: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page<T> {
    pub entries: Vec<T>,
    pub next: Option<TagCursor>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagFilter {
    kind: String,
    label: String,
}

impl TagFilter {
    pub fn new(kind: &str, label: &str) -> Self {
        Self {
            kind: kind.to_string(),
            label: label.to_string(),
        }
    }

    pub fn admits(&self, tag: &TypedTag) -> bool {
        tag.tag_type().to_string().contains(&self.kind)
            && tag.label.as_str().contains(&self.label)
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

fn is_custom(tag_type: &TagType) -> bool {
    matches!(tag_type, TagType::Custom(_))
}

fn is_custom_name(name: &str) -> bool {
    let tag_type = TagType::from(name.to_string());
    is_custom(&tag_type)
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
    let tag_type = name.strip_prefix("type=")?;
    has_parquet(path).then(|| tag_type.to_string())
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

fn admit_tag_row(
    row: &str,
    custom: bool,
    filter: &TagFilter,
) -> Option<TypedTag> {
    let tag = parse_tag_row(row)?;
    let kind_ok = is_custom(&tag.tag_type()) == custom;
    (kind_ok && filter.admits(&tag)).then_some(tag)
}

pub(crate) fn escape_ttql_quoted(raw: &str, glob_meta: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' if glob_meta => out.push_str("\\\\\\\\"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '*' | '?' | '[' | ']' if glob_meta => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn tag_exact_query(tag: &TypedTag) -> String {
    let escaped = escape_ttql_quoted(&tag.to_string(), false);
    format!("tag:\"{escaped}\"")
}

pub(super) fn tag_glob_query(type_name: &str, filter: &str) -> String {
    let kind = escape_ttql_quoted(type_name, true);
    match filter.is_empty() {
        true => format!("tag:\"{kind}:*\""),
        false => {
            let label = escape_ttql_quoted(filter, true);
            format!("tag:\"{kind}:*{label}*\"")
        }
    }
}

pub(super) fn parse_tag_row(row: &str) -> Option<TypedTag> {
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

struct CachedSearch {
    query: String,
    order: Vec<SortOrder>,
    short: bool,
    items: Vec<Item>,
}

impl CachedSearch {
    fn matches(&self, query: &str, order: &[SortOrder], short: bool) -> bool {
        self.query == query && self.order == order && self.short == short
    }
}

pub struct Db {
    store: Store,
    registry: TagRegistry,
    owned_root: Option<PathBuf>,
    page_cache: RefCell<Option<CachedSearch>>,
    type_names: RefCell<Option<Vec<String>>>,
    tag_partitions: RefCell<Option<BTreeMap<String, usize>>>,
}

fn write_samples(files: &Path) -> Result<()> {
    let notes = (0..SAMPLE_NOTES).map(|n| format!("notes/note_{n:03}.txt"));
    let names = SAMPLE_FILES.iter().map(|name| name.to_string());
    for name in names.chain(notes) {
        let path = files.join(&name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, name)?;
    }
    Ok(())
}

#[cfg(test)]
fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let dst_path = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &dst_path)?;
        } else {
            std::fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
fn sample_template_root() -> &'static Path {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let name = format!("selector-mock-tpl-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root)
                .expect("sample template dir must be creatable");
            let root = root
                .canonicalize()
                .expect("sample template must canonicalize");
            let _db = Db::build_sample_root(&root, None)
                .expect("sample template db must build");
            root
        })
        .as_path()
}

fn create_temp_root() -> Result<PathBuf> {
    let serial = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
    let name = format!("selector-mock-{}-{serial}", std::process::id());
    let root = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&root)?;
    Ok(root.canonicalize()?)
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
        Ok(Self {
            store,
            registry,
            owned_root,
            page_cache: RefCell::new(None),
            type_names: RefCell::new(None),
            tag_partitions: RefCell::new(None),
        })
    }

    fn build_sample_root(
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
        thread_local! {
            static SHARED: RefCell<Option<Rc<Db>>> = const {
                RefCell::new(None)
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

    fn invalidate_cache(&self) {
        self.page_cache.borrow_mut().take();
        self.type_names.borrow_mut().take();
        self.tag_partitions.borrow_mut().take();
    }

    fn tag_partitions(&self) -> BTreeMap<String, usize> {
        if let Some(cached) = self.tag_partitions.borrow().clone() {
            return cached;
        }
        let counts = scan_tag_partitions(&self.store);
        self.tag_partitions.replace(Some(counts.clone()));
        counts
    }

    pub(super) fn partition_origins(&self, type_name: &str) -> usize {
        self.tag_partitions().get(type_name).copied().unwrap_or(0)
    }

    pub(super) fn partition_sources(
        &self,
        custom: bool,
        filter: &TagFilter,
    ) -> Vec<String> {
        self.tag_partitions()
            .into_keys()
            .filter(|name| is_custom_name(name) == custom)
            .filter(|name| name.contains(&filter.kind))
            .map(|name| tag_glob_query(&name, &filter.label))
            .collect()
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

    fn seed(&self, search: &str, tag: &str) -> Result<EditResponse> {
        self.invalidate_cache();
        ttfm::edit::edit_with_io(
            &self.store,
            &self.registry,
            search,
            Some(tag),
            QueryType::Tag,
            None,
            WriteOptions::noconfirm(),
            &mut Vec::new(),
            &mut std::io::empty(),
            &mut std::io::sink(),
        )
    }

    fn slice_page(
        items: &[Item],
        query: &str,
        n: usize,
        offset: usize,
    ) -> SearchResponse {
        let start = offset.min(items.len());
        let end = start.saturating_add(n).min(items.len());
        let has_more = end < items.len();
        let results = items[start..end].to_vec();
        SearchResponse::from_results(results, None, has_more, n, offset, query)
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
        let hit =
            self.page_cache.borrow().as_ref().is_some_and(|c| {
                c.matches(query, &options.order, options.short)
            });
        if !hit {
            let full_options = SearchOptions {
                n: None,
                offset: None,
                cid: None,
                cache: false,
                order: options.order.clone(),
                short: options.short,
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
                short: options.short,
                items: full.results,
            }));
        }
        let offset = options.offset.unwrap_or(0);
        let cache = self.page_cache.borrow();
        let items =
            &cache.as_ref().expect("page_cache was just populated").items;
        Ok(Self::slice_page(items, query, n, offset))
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
        self.invalidate_cache();
        ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            search,
            edit,
            query_type,
            None,
            WriteOptions::interactive().on_confirm(ConfirmMode::Always),
            &mut Vec::new(),
            prompt,
        )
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
        found.map(|res| res.results).unwrap_or_default()
    }

    // The side panes only list tags, so a failed listing shows them empty.
    fn titles(&self, query: &str) -> Vec<String> {
        self.short_hits(query, None)
            .iter()
            .map(item_title)
            .collect()
    }

    // The side pane only lists these rows, so a failed listing shows no rows.
    fn rows(&self, query: &str, offset: usize) -> (Vec<String>, bool) {
        let options = SearchOptions {
            n: Some(TAG_PAGE),
            offset: Some(offset),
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
        let Ok(found) = found else {
            return (Vec::new(), false);
        };
        let titles = found.results.iter().map(item_title).collect();
        (titles, found.has_more)
    }

    fn paged<T>(
        &self,
        sources: &[String],
        from: TagCursor,
        keep: impl Fn(usize, &str) -> Option<T>,
    ) -> Page<T> {
        let mut entries = Vec::new();
        let mut at = from;
        while let Some(query) = sources.get(at.source) {
            let (rows, has_more) = self.rows(query, at.offset);
            for row in &rows {
                at.offset += 1;
                entries.extend(keep(at.source, row));
                if entries.len() == TAG_PAGE {
                    return Page {
                        entries,
                        next: Some(at),
                    };
                }
            }
            if !has_more || rows.is_empty() {
                at = TagCursor {
                    source: at.source + 1,
                    offset: 0,
                };
            }
        }
        Page {
            entries,
            next: None,
        }
    }

    fn finds(&self, query: &str) -> bool {
        !self.short_hits(query, Some(1)).is_empty()
    }

    pub(super) fn lookup_tag_kind(&self, tag: &TypedTag) -> Option<ItemKind> {
        let type_name = tag.tag_type().to_string();
        let origins = self.partition_origins(&type_name);
        if origins == 0 {
            let excluded = self.registry.is_excluded_from_tags(&type_name);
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

    fn is_defined(&self, tag: &TypedTag) -> bool {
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
        let found = self.items(&query).ok()?;
        found.into_iter().find(|item| {
            item.item_kind == ItemKind::Tag && item_title(item) == exact_text
        })
    }

    pub fn find_type_item(&self, tag_type: &TagType) -> Option<Item> {
        let name = tag_type.to_string();
        let found = self.items("type:*").ok()?;
        found.into_iter().find(|item| {
            item.item_kind == ItemKind::Type && item_title(item) == name
        })
    }

    pub(super) fn tag_page(
        &self,
        custom: bool,
        filter: &TagFilter,
        from: TagCursor,
    ) -> Page<TypedTag> {
        let sources = self.partition_sources(custom, filter);
        self.paged(&sources, from, |_, row| admit_tag_row(row, custom, filter))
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

    pub fn type_page(&self, filter: &str, from: TagCursor) -> Page<TagType> {
        let matching: Vec<TagType> = self
            .type_names()
            .into_iter()
            .filter(|name| name.contains(filter))
            .map(TagType::from)
            .collect();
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

    pub fn create_type(&self, tag_type: &TagType) -> Result<bool> {
        if self.knows_type(tag_type) {
            return Ok(false);
        }
        self.invalidate_cache();
        let name = tag_type.to_string();
        ttfm::add_item(&self.store, &self.registry, "type", &name)?;
        Ok(true)
    }

    pub fn create_tag(&self, tag: &TypedTag) -> Result<bool> {
        if self.is_defined(tag) {
            return Ok(false);
        }
        self.invalidate_cache();
        let content = tag.to_string();
        ttfm::add_item(&self.store, &self.registry, "tag", &content)?;
        Ok(true)
    }

    pub fn register(&self, paths: &[PathBuf]) -> Result<Vec<ItemId>> {
        self.invalidate_cache();
        Indexer::new(&self.store, &self.registry).run(paths, None, false)?;
        self.ids_of(paths)
    }

    pub fn ids_of(&self, paths: &[PathBuf]) -> Result<Vec<ItemId>> {
        let mut ids = Vec::new();
        for path in paths {
            let (Some(parent), Some(name)) = (path.parent(), path.file_name())
            else {
                continue;
            };
            let query = format!(
                "parentdir:\"{}\" & name:\"{}\"",
                parent.display(),
                name.to_string_lossy()
            );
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

    use super::Db;
    use crate::model::tags::parse_tag;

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

        let missing = parse_tag("project:does_not_exist").unwrap();
        assert!(db.find_tag_item(&missing).is_none());

        let mood = TagType::from("mood");
        assert!(db.find_type_item(&mood).is_none());
        assert!(db.create_type(&mood).unwrap());
        let found_type = db.find_type_item(&mood).unwrap();
        assert_eq!(found_type.item_kind, ItemKind::Type);
        assert!(found_type.id.is_stored());
    }
}
