#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::sync::OnceLock;

use anyhow::{bail, Result};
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

use super::tags::{
    can_delete_library_tag, can_delete_library_type, id_query, item_title,
    meta_wildcard_tags, parse_tag, resolve_type_properties, tag_text,
    TypeProperties,
};

pub const PAGE_SIZE: usize = 60;
pub const TAG_PAGE: usize = 20;
const PANEL_LIMIT: usize = 200;
const TAG_CACHE_LIMIT: usize = 8;
const CROSS_PROBE_LIMIT: usize = 100;
const SAMPLE_FILES: &[&str] = &[
    "selector/src/main.rs",
    "selector/src/ui.rs",
    "selector/README.md",
    "selector/Cargo.toml",
    "docs/design.md",
    "docs/meeting.txt",
    "photos/cat.png",
    "photos/sea.jpg",
    "photos/panorama.jpg",
    "photos/tower.jpg",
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

/// Counts of stored items and definitions affected by a library delete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeleteSummary {
    pub affected_items: usize,
    pub stored_tag_defs: usize,
    pub stored_type_defs: usize,
}

impl DeleteSummary {
    pub fn is_empty(&self) -> bool {
        self.affected_items == 0
            && self.stored_tag_defs == 0
            && self.stored_type_defs == 0
    }
}

/// Outcome counts reported after deleting Tags or Types from the Library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeleteResult {
    pub untagged_items: usize,
    pub deleted_defs: usize,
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
    kind: String,
    label: String,
    any: String,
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

    #[cfg(test)]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    #[cfg(test)]
    pub fn label(&self) -> &str {
        &self.label
    }

    #[cfg(test)]
    pub fn any_query(&self) -> &str {
        &self.any
    }
}

fn is_custom(tag_type: &TagType) -> bool {
    matches!(tag_type, TagType::Custom(_))
}

fn is_custom_name(name: &str) -> bool {
    let tag_type = TagType::from(name.to_string());
    is_custom(&tag_type)
}

fn dedup_tags(tags: &[TypedTag]) -> Result<Vec<TypedTag>> {
    if tags.is_empty() {
        bail!("削除対象のタグが指定されていません");
    }
    let mut out = Vec::new();
    for tag in tags {
        if !can_delete_library_tag(tag) {
            bail!("削除できないタグが含まれています: {tag}");
        }
        if !out.contains(tag) {
            out.push(tag.clone());
        }
    }
    Ok(out)
}

fn dedup_types(types: &[TagType]) -> Result<Vec<TagType>> {
    if types.is_empty() {
        bail!("削除対象の Type が指定されていません");
    }
    let mut out = Vec::new();
    for tag_type in types {
        if !can_delete_library_type(tag_type) {
            bail!("削除できない Type が含まれています: {tag_type}");
        }
        if !out.contains(tag_type) {
            out.push(tag_type.clone());
        }
    }
    Ok(out)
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

#[derive(Clone, Copy)]
enum AttrKind {
    String,
    Integer,
}

const EXTRA_SYSTEM_ATTRS: &[(&str, AttrKind)] = &[
    ("hash", AttrKind::String),
    ("item_id", AttrKind::Integer),
    ("item_kind", AttrKind::String),
    ("mtime", AttrKind::Integer),
    ("origin", AttrKind::String),
    ("rank", AttrKind::Integer),
    ("size", AttrKind::Integer),
];

fn is_extra_system_attr(name: &str) -> bool {
    EXTRA_SYSTEM_ATTRS.iter().any(|(attr, _)| *attr == name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceMatch {
    All,
    ExactOnly,
    NonExactOnly,
}

#[derive(Clone, Debug, PartialEq)]
enum TagSource {
    Static(Vec<TypedTag>),
    Dictionary { query: String, mode: SourceMatch },
    Projection { query: String, mode: SourceMatch },
}

#[cfg(test)]
impl TagSource {
    fn query(&self) -> Option<&str> {
        match self {
            Self::Static(_) => None,
            Self::Dictionary { query, .. } | Self::Projection { query, .. } => {
                Some(query)
            }
        }
    }
}

fn matches_source_mode(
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

fn exact_dict_query(type_name: &str, label: &str) -> String {
    let has_glob = |s: &str| s.contains(['*', '?', '[']);
    if has_glob(type_name) || has_glob(label) {
        return tag_glob_query(type_name, label);
    }
    let kind = escape_ttql_quoted(type_name, false);
    let val = escape_ttql_quoted(label, false);
    format!("tag:\"{kind}:{val}\"")
}

fn projection_exact_query(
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

fn projection_query(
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

fn admit_projection_tag(tag: &TypedTag, filter: &TagFilter) -> bool {
    let label = tag.label.as_str();
    !label.is_empty()
        && label != "NULL"
        && !is_custom(&tag.tag_type())
        && filter.admits(tag)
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

#[derive(Default)]
struct CrossDictCache {
    exact: Option<(String, Vec<TypedTag>)>,
    partial: Option<(String, Vec<TypedTag>, bool)>,
}

impl CrossDictCache {
    fn clear(&mut self) {
        self.exact = None;
        self.partial = None;
    }
}

struct CachedTagQuery {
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

pub struct Db {
    store: Store,
    registry: TagRegistry,
    owned_root: Option<PathBuf>,
    page_cache: RefCell<Option<CachedSearch>>,
    type_names: RefCell<Option<Vec<String>>>,
    tag_partitions: RefCell<Option<BTreeMap<String, usize>>>,
    tag_cache: RefCell<Vec<CachedTagQuery>>,
    cross_dict_cache: RefCell<CrossDictCache>,
    #[cfg(test)]
    tag_query_count: Cell<usize>,
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in bytes {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn cat_pixel(x: u32, y: u32) -> [u8; 3] {
    let (dx, dy) = (x as i32 - 64, y as i32 - 54);
    let ear_l =
        x >= 34 && x <= 50 && y >= 18 && (y as i32) >= 42 - (x as i32 - 34);
    let ear_r =
        x >= 78 && x <= 94 && y >= 18 && (y as i32) >= 42 - (94 - x as i32);
    let in_head = dx * dx + dy * dy <= 28 * 28;
    let eye_l = (x as i32 - 53).pow(2) + (y as i32 - 50).pow(2) <= 9;
    let eye_r = (x as i32 - 75).pow(2) + (y as i32 - 50).pow(2) <= 9;
    let nose = (x as i32 - 64).abs() <= 3 && y >= 58 && y <= 61;
    if eye_l || eye_r {
        return [40, 35, 45];
    }
    if nose {
        return [230, 120, 140];
    }
    if in_head || ear_l || ear_r {
        return [235, 165, 95];
    }
    [244, 238, 224]
}

fn sample_cat_png() -> Vec<u8> {
    let (w, h) = (128_u32, 96_u32);
    let mut raw = Vec::with_capacity((h * (1 + w * 3)) as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend_from_slice(&cat_pixel(x, y));
        }
    }
    let mut zlib = Vec::with_capacity(raw.len() + 11);
    zlib.extend_from_slice(&[0x78, 0x01, 0x01]);
    let len = raw.len() as u16;
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

struct JpegBits {
    out: Vec<u8>,
    acc: u32,
    bits: u8,
}

impl JpegBits {
    fn write_bits(&mut self, value: u32, count: u8) {
        self.acc = (self.acc << count) | (value & ((1_u32 << count) - 1));
        self.bits += count;
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = ((self.acc >> self.bits) & 0xFF) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0x00);
            }
        }
    }

    fn write_dc(&mut self, diff: i32) {
        if diff == 0 {
            return self.write_bits(0, 1);
        }
        let cat = (diff.unsigned_abs().ilog2() + 1) as u8;
        for _ in 0..cat {
            self.write_bits(1, 1);
        }
        self.write_bits(0, 1);
        let mant = if diff > 0 {
            diff as u32
        } else {
            (diff + (1 << cat) - 1) as u32
        };
        self.write_bits(mant, cat);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            let pad = 8 - self.bits;
            self.write_bits((1_u32 << pad) - 1, pad);
        }
        self.out
    }
}

fn sea_block_rgb(bx: u32, by: u32) -> [f64; 3] {
    if by < 6 {
        let sun = (bx as i32 - 12).pow(2) + (by as i32 - 2).pow(2) <= 2;
        if sun {
            return [255.0, 215.0, 95.0];
        }
        return [110.0, 185.0, 240.0];
    }
    if (bx + by) % 3 == 0 {
        return [55.0, 145.0, 210.0];
    }
    [25.0, 95.0, 175.0]
}

fn rgb_to_ycbcr_q8(rgb: [f64; 3]) -> [i32; 3] {
    let [r, g, b] = rgb;
    let y = (0.299 * r + 0.587 * g + 0.114 * b).round() as i32 - 128;
    let cb = (-0.1687 * r - 0.3313 * g + 0.5 * b).round() as i32;
    let cr = (0.5 * r - 0.4187 * g - 0.0813 * b).round() as i32;
    [y.clamp(-128, 127), cb.clamp(-128, 127), cr.clamp(-128, 127)]
}

fn push_dht(out: &mut Vec<u8>, info: u8, counts: &[u8; 16], vals: &[u8]) {
    let len = (2 + 1 + 16 + vals.len()) as u16;
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&len.to_be_bytes());
    out.push(info);
    out.extend_from_slice(counts);
    out.extend_from_slice(vals);
}

fn panorama_block_rgb(bx: u32, by: u32) -> [f64; 3] {
    if by < 78 {
        let ridge = 76 - ((bx as i32 - 250).abs() / 8);
        if (by as i32) >= ridge {
            return [72.0, 96.0, 128.0];
        }
        let glow = (bx as f64 / 500.0) * 65.0;
        return [125.0 + glow, 175.0, 238.0];
    }
    if (bx + by) % 4 == 0 {
        return [42.0, 130.0, 185.0];
    }
    [28.0, 92.0, 152.0]
}

fn tower_block_rgb(bx: u32, by: u32) -> [f64; 3] {
    let half_w = ((by as i32) / 38).clamp(2, 34);
    let in_spire = by >= 55 && (bx as i32 - 75).abs() <= half_w;
    if in_spire {
        if (bx + by) % 5 == 0 {
            return [238.0, 210.0, 140.0];
        }
        return [185.0, 95.0, 82.0];
    }
    let sky = (by as f64 / 500.0) * 70.0;
    [90.0 + sky, 145.0, 220.0 - sky * 0.5]
}

fn encode_sample_jpg(
    w: u16,
    h: u16,
    block_rgb: impl Fn(u32, u32) -> [f64; 3],
) -> Vec<u8> {
    let mut jpg = Vec::new();
    jpg.extend_from_slice(&[
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01,
        0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
    ]);
    jpg.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    jpg.extend_from_slice(&[8_u8; 64]);
    let [hb0, hb1] = h.to_be_bytes();
    let [wb0, wb1] = w.to_be_bytes();
    jpg.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x11, 0x08, hb0, hb1, wb0, wb1, 0x03, 0x01, 0x11,
        0x00, 0x02, 0x11, 0x00, 0x03, 0x11, 0x00,
    ]);
    push_dht(
        &mut jpg,
        0x00,
        &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    );
    push_dht(
        &mut jpg,
        0x10,
        &[1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[0x00, 0x01],
    );
    jpg.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x00,
        0x3F, 0x00,
    ]);
    let mut bits = JpegBits {
        out: jpg,
        acc: 0,
        bits: 0,
    };
    let mut prev = [0_i32; 3];
    for by in 0..(h as u32 / 8) {
        for bx in 0..(w as u32 / 8) {
            let ycc = rgb_to_ycbcr_q8(block_rgb(bx, by));
            for c in 0..3 {
                bits.write_dc(ycc[c] - prev[c]);
                prev[c] = ycc[c];
                bits.write_bits(0, 1);
            }
        }
    }
    let mut out = bits.finish();
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

fn sample_sea_jpg() -> Vec<u8> {
    encode_sample_jpg(128, 96, sea_block_rgb)
}

fn sample_panorama_jpg() -> Vec<u8> {
    encode_sample_jpg(4000, 1200, panorama_block_rgb)
}

fn sample_tower_jpg() -> Vec<u8> {
    encode_sample_jpg(1200, 4000, tower_block_rgb)
}

fn sample_text_body(name: &str) -> String {
    match name {
        "selector/README.md" => [
            "# TTFM Selector",
            "",
            "Typed Tag File Manager (TTFM) の GUI クライアントモックです。",
            "",
            "## 主な機能",
            "- TTQL によるタグ検索とブロック編集",
            "- 左ペイン: ホーム / ピン留め / お気に入り / クエリ履歴",
            "- 中央ペイン: アイテム一覧とフォーカスカードプレビュー",
            "- 下ペイン: 仮置きステージとスタック操作",
            "- 右ペイン: タグ・Type ライブラリとインスペクタ",
            "",
            "## プレビュー",
            "画像・テキスト・Note・ディレクトリの確認に対応しています。",
        ]
        .join("\n"),
        "selector/src/main.rs" => [
            "mod app;",
            "mod ui;",
            "",
            "fn main() {",
            "    println!(\"TTFM Selector starting...\");",
            "    app::run();",
            "}",
        ]
        .join("\n"),
        "selector/src/ui.rs" => [
            "pub struct Theme {",
            "    pub accent: &'static str,",
            "    pub compact: bool,",
            "}",
            "",
            "impl Default for Theme {",
            "    fn default() -> Self {",
            "        Self { accent: \"#3584e4\", compact: false }",
            "    }",
            "}",
        ]
        .join("\n"),
        "selector/Cargo.toml" => [
            "[package]",
            "name = \"selector\"",
            "version = \"0.0.1\"",
            "edition = \"2021\"",
        ]
        .join("\n"),
        "docs/design.md" => [
            "# Focus Card Preview Design",
            "",
            "1. 単体アイテムのフォーカス時にプレビューを表示する",
            "2. 画像・テキスト・Note・ディレクトリをサポートする",
            "3. 小 / 中 / 大 の 3 段階サイズを種別毎に永続化する",
            "4. 大プレビューではビューワー操作を提供する",
        ]
        .join("\n"),
        "docs/meeting.txt" => [
            "議事録メモ (2026-12-04)",
            "- フォーカスカードのプレビュー仕様を確認",
            "- 左右キーでの前後アイテムめくりを追加",
            "- 行番号表示と画像ズーム・パンに対応",
        ]
        .join("\n"),
        other => {
            if let Some(stem) = other
                .strip_prefix("notes/note_")
                .and_then(|s| s.strip_suffix(".txt"))
            {
                return format!("note {stem}\nsample text");
            }
            format!("{other}\n\nSample item preview line 1.\nLine 2.\n")
        }
    }
}

fn sample_file_bytes(name: &str) -> Vec<u8> {
    if name.ends_with(".png") {
        return sample_cat_png();
    }
    match name {
        "photos/panorama.jpg" => sample_panorama_jpg(),
        "photos/tower.jpg" => sample_tower_jpg(),
        _ if name.ends_with(".jpg") => sample_sea_jpg(),
        _ => sample_text_body(name).into_bytes(),
    }
}

fn write_samples(files: &Path) -> Result<()> {
    let notes = (0..SAMPLE_NOTES).map(|n| format!("notes/note_{n:03}.txt"));
    let names = SAMPLE_FILES.iter().map(|name| name.to_string());
    for name in names.chain(notes) {
        let path = files.join(&name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, sample_file_bytes(&name))?;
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

#[cfg(test)]
type SharedSampleSlot = std::mem::ManuallyDrop<RefCell<Option<Rc<Db>>>>;

impl Db {
    fn open_db_dir(
        db_dir: PathBuf,
        owned_root: Option<PathBuf>,
    ) -> Result<Self> {
        let store = Store::open(db_dir)?;
        let registry = TagRegistry::with_standard();
        let indexer = Indexer::new(&store, &registry);
        indexer.initialize_tables()?;
        let _ = registry.load_type_configs(&store);
        Ok(Self {
            store,
            registry,
            owned_root,
            page_cache: RefCell::new(None),
            type_names: RefCell::new(None),
            tag_partitions: RefCell::new(None),
            tag_cache: RefCell::new(Vec::new()),
            cross_dict_cache: RefCell::new(CrossDictCache::default()),
            #[cfg(test)]
            tag_query_count: Cell::new(0),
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

    fn invalidate_cache(&self) {
        self.page_cache.borrow_mut().take();
        self.type_names.borrow_mut().take();
        self.tag_partitions.borrow_mut().take();
        self.tag_cache.borrow_mut().clear();
        self.cross_dict_cache.borrow_mut().clear();
    }

    #[cfg(test)]
    pub(super) fn reset_tag_query_count(&self) {
        self.tag_query_count.set(0);
    }

    #[cfg(test)]
    pub(super) fn tag_query_count(&self) -> usize {
        self.tag_query_count.get()
    }

    fn count_tag_query(&self) {
        #[cfg(test)]
        self.tag_query_count.set(self.tag_query_count.get() + 1);
    }

    fn refresh_type_configs(&self) {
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

    pub(super) fn partition_origins(&self, type_name: &str) -> usize {
        self.tag_partitions().get(type_name).copied().unwrap_or(0)
    }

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
    pub(super) fn partition_sources(
        &self,
        custom: bool,
        filter: &TagFilter,
    ) -> Vec<String> {
        self.tag_sources(custom, filter)
            .into_iter()
            .filter_map(|src| src.query().map(str::to_string))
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

    fn edit_noconfirm(
        &self,
        search: &str,
        edit: Option<&str>,
        query_type: QueryType,
    ) -> Result<EditResponse> {
        self.invalidate_cache();
        let res = ttfm::edit::edit_with_io(
            &self.store,
            &self.registry,
            search,
            edit,
            query_type,
            None,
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
        let res = ttfm::edit::edit_with_prompt(
            &self.store,
            &self.registry,
            search,
            edit,
            query_type,
            None,
            WriteOptions::interactive().on_confirm(ConfirmMode::Always),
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
        found.map(|res| res.results).unwrap_or_default()
    }

    // The side panes only list tags, so a failed listing shows them empty.
    fn titles(&self, query: &str) -> Vec<String> {
        self.short_hits(query, None)
            .iter()
            .map(item_title)
            .collect()
    }

    // The side pane only list these rows, so a failed listing shows no rows.
    fn rows(&self, query: &str, offset: usize) -> (Vec<String>, bool) {
        self.count_tag_query();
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

    fn projection_rows(
        &self,
        query: &str,
        offset: usize,
    ) -> (Vec<Option<TypedTag>>, bool) {
        self.count_tag_query();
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
        let tags = found
            .results
            .iter()
            .map(|item| item.representative.tags.first().cloned())
            .collect();
        (tags, found.has_more)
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

    pub(super) fn lookup_tag_kind(&self, tag: &TypedTag) -> Option<ItemKind> {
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

    pub fn create_type(&self, tag_type: &TagType) -> Result<bool> {
        if self.knows_type(tag_type) {
            return Ok(false);
        }
        self.invalidate_cache();
        let name = tag_type.to_string();
        ttfm::add_item(&self.store, &self.registry, "type", &name)?;
        self.refresh_type_configs();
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
    fn shared_samples_tls_slot_has_no_destructor() {
        assert!(!std::mem::needs_drop::<super::SharedSampleSlot>());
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

        let missing = parse_tag("project:does_not_exist").unwrap();
        assert!(db.find_tag_item(&missing).is_none());

        let mood = TagType::from("mood");
        assert!(db.find_type_item(&mood).is_none());
        assert!(db.create_type(&mood).unwrap());
        let found_type = db.find_type_item(&mood).unwrap();
        assert_eq!(found_type.item_kind, ItemKind::Type);
        assert!(found_type.id.is_stored());
    }

    #[test]
    fn sample_file_bytes_produce_valid_png_jpg_and_multiline_text() {
        let png = super::sample_file_bytes("photos/cat.png");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        let jpg = super::sample_file_bytes("photos/sea.jpg");
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(jpg.ends_with(&[0xFF, 0xD9]));

        let readme = super::sample_file_bytes("selector/README.md");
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
                super::sample_file_bytes("photos/panorama.jpg"),
            )
            .unwrap();
            std::fs::write(
                &tower_path,
                super::sample_file_bytes("photos/tower.jpg"),
            )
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
