use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use relm4::gtk::gdk_pixbuf::Pixbuf;
use ttfm::types::ItemId;
use ttfm::{Item, ItemKind};

use super::prefs::cache_satisfies;
use crate::domain::tags::{is_dir, item_path};
use crate::focus::preview::{
    decode_utf8_prefix, is_gztext, is_image_path, read_directory_preview,
    DirEntryPreview, PreviewContent,
};

pub const TEXT_THUMB_BYTES: usize = 8192;
pub const TEXT_THUMB_LINES: usize = 48;
pub const TEXT_THUMB_LINE_CHARS: usize = 200;
pub const DIR_THUMB_LIMIT: usize = 8;
const CACHE_MAX_ENTRIES: usize = 512;
const CACHE_MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbSource {
    Image {
        path: PathBuf,
        mtime: Option<i64>,
    },
    TextFile {
        path: PathBuf,
        mtime: Option<i64>,
        is_gz: bool,
    },
    Directory {
        path: PathBuf,
        mtime: Option<i64>,
    },
    None,
}

impl ThumbSource {
    pub fn mtime(&self) -> Option<i64> {
        match self {
            Self::Image { mtime, .. }
            | Self::TextFile { mtime, .. }
            | Self::Directory { mtime, .. } => *mtime,
            Self::None => None,
        }
    }
}

pub fn thumb_source_for(item: &Item) -> ThumbSource {
    let mtime = item.intrinsic.mtime.map(|m| m.0);
    if item.item_kind != ItemKind::File {
        return ThumbSource::None;
    }
    let Some(path) = item_path(item) else {
        return ThumbSource::None;
    };
    if is_dir(item) || path.is_dir() {
        return ThumbSource::Directory { path, mtime };
    }
    if is_gztext(item) {
        return ThumbSource::TextFile {
            path,
            mtime,
            is_gz: true,
        };
    }
    if is_image_path(&path) {
        return ThumbSource::Image { path, mtime };
    }
    ThumbSource::TextFile {
        path,
        mtime,
        is_gz: false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbData {
    RgbaImage {
        width: i32,
        height: i32,
        pixels: Vec<u8>,
        rowstride: i32,
        max_dim: i32,
        is_original: bool,
    },
    TextSnippet {
        lines: Vec<String>,
        truncated: bool,
    },
    DirSnippet {
        entries: Vec<DirEntryPreview>,
        truncated: bool,
    },
    Unavailable,
}

impl ThumbData {
    fn byte_len(&self) -> usize {
        match self {
            Self::RgbaImage { pixels, .. } => pixels.len(),
            Self::TextSnippet { lines, .. } => {
                lines.iter().map(String::len).sum()
            }
            Self::DirSnippet { entries, .. } => {
                entries.iter().map(|e| e.name.len() + 16).sum()
            }
            Self::Unavailable => 0,
        }
    }
}

fn pixbuf_to_rgba(mut pb: Pixbuf, is_original: bool) -> ThumbData {
    if let Some(oriented) = pb.apply_embedded_orientation() {
        pb = oriented;
    }
    if !pb.has_alpha() {
        // Alpha conversion failure falls back to dimension check below.
        if let Ok(with_alpha) = pb.add_alpha(false, 0, 0, 0) {
            pb = with_alpha;
        }
    }
    let width = pb.width();
    let height = pb.height();
    let rowstride = pb.rowstride();
    if width <= 0
        || height <= 0
        || pb.n_channels() != 4
        || pb.bits_per_sample() != 8
    {
        return ThumbData::Unavailable;
    }
    let pixels = pb.read_pixel_bytes().to_vec();
    ThumbData::RgbaImage {
        width,
        height,
        pixels,
        rowstride,
        max_dim: width.max(height),
        is_original,
    }
}

/// Decode `path` scaled to fit `target_px` without ever upscaling.
pub fn decode_image_thumb(path: &Path, target_px: i32) -> ThumbData {
    let target = target_px.max(1);
    let Some((_, orig_w, orig_h)) = Pixbuf::file_info(path) else {
        return ThumbData::Unavailable;
    };
    let orig_max = orig_w.max(orig_h);
    let (pb, is_original) = if orig_max > 0 && orig_max <= target {
        // Invalid or unreadable image falls back to icon placeholder.
        (Pixbuf::from_file(path).ok(), true)
    } else {
        // Invalid or unreadable image falls back to icon placeholder.
        (
            Pixbuf::from_file_at_scale(path, target, target, true).ok(),
            false,
        )
    };
    let Some(pb) = pb else {
        return ThumbData::Unavailable;
    };
    pixbuf_to_rgba(pb, is_original)
}

fn snippet_from_text(text: &str, byte_truncated: bool) -> ThumbData {
    let mut lines = Vec::new();
    let mut extra_lines = false;
    for (idx, raw) in text.lines().enumerate() {
        if idx >= TEXT_THUMB_LINES {
            extra_lines = true;
            break;
        }
        let mut line: String =
            raw.chars().take(TEXT_THUMB_LINE_CHARS).collect();
        if raw.chars().count() > TEXT_THUMB_LINE_CHARS {
            line.push('…');
        }
        lines.push(line);
    }
    ThumbData::TextSnippet {
        lines,
        truncated: byte_truncated || extra_lines,
    }
}

pub fn load_text_thumb(path: &Path) -> ThumbData {
    // Unreadable files fall back to the icon placeholder.
    let Ok(meta) = fs::metadata(path) else {
        return ThumbData::Unavailable;
    };
    if !meta.is_file() {
        return ThumbData::Unavailable;
    }
    // Unreadable files fall back to the icon placeholder.
    let Ok(file) = File::open(path) else {
        return ThumbData::Unavailable;
    };
    let total = meta.len() as usize;
    let mut buf = Vec::with_capacity(TEXT_THUMB_BYTES.min(total));
    // Read errors fall back to the icon placeholder.
    if file
        .take(TEXT_THUMB_BYTES as u64)
        .read_to_end(&mut buf)
        .is_err()
    {
        return ThumbData::Unavailable;
    }
    let truncated = total > buf.len();
    let Some(text) = decode_utf8_prefix(&buf, truncated) else {
        return ThumbData::Unavailable;
    };
    snippet_from_text(&text, truncated)
}

pub fn load_gztext_thumb(path: &Path) -> ThumbData {
    // Unreadable or invalid gztext falls back to the icon placeholder.
    let Ok(raw) = ttfm::itemdata::read_itemdata(
        path,
        true,
        ttfm::itemdata::MAX_ITEMDATA_BYTES,
    ) else {
        return ThumbData::Unavailable;
    };
    if raw.len() <= TEXT_THUMB_BYTES {
        return snippet_from_text(&raw, false);
    }
    let mut cut = TEXT_THUMB_BYTES;
    while cut > 0 && !raw.is_char_boundary(cut) {
        cut -= 1;
    }
    snippet_from_text(&raw[..cut], true)
}

pub fn load_dir_thumb(path: &Path) -> ThumbData {
    match read_directory_preview(path, DIR_THUMB_LIMIT) {
        Some(PreviewContent::Directory { entries, truncated }) => {
            ThumbData::DirSnippet { entries, truncated }
        }
        _ => ThumbData::Unavailable,
    }
}

pub fn load_thumb(source: &ThumbSource, target_px: i32) -> ThumbData {
    match source {
        ThumbSource::Image { path, .. } => decode_image_thumb(path, target_px),
        ThumbSource::TextFile {
            path, is_gz: true, ..
        } => load_gztext_thumb(path),
        ThumbSource::TextFile {
            path, is_gz: false, ..
        } => load_text_thumb(path),
        ThumbSource::Directory { path, .. } => load_dir_thumb(path),
        ThumbSource::None => ThumbData::Unavailable,
    }
}

struct CacheEntry {
    mtime: Option<i64>,
    data: ThumbData,
    bytes: usize,
    tick: u64,
}

fn keep_higher_res(prev: &ThumbData, next: &ThumbData) -> bool {
    let (
        ThumbData::RgbaImage {
            max_dim: old_max,
            is_original: old_orig,
            ..
        },
        ThumbData::RgbaImage {
            max_dim: new_max,
            is_original: new_orig,
            ..
        },
    ) = (prev, next)
    else {
        return false;
    };
    *old_orig || (!new_orig && *new_max <= *old_max)
}

#[derive(Default)]
pub struct ThumbCache {
    entries: HashMap<ItemId, CacheEntry>,
    total_bytes: usize,
    tick: u64,
}

impl ThumbCache {
    pub fn get(
        &mut self,
        id: ItemId,
        mtime: Option<i64>,
        min_px: i32,
    ) -> Option<&ThumbData> {
        let valid = self.entries.get(&id).is_some_and(|entry| {
            if entry.mtime != mtime {
                return false;
            }
            match &entry.data {
                ThumbData::RgbaImage {
                    max_dim,
                    is_original,
                    ..
                } => cache_satisfies(*max_dim, *is_original, min_px),
                _ => true,
            }
        });
        if !valid {
            return None;
        }
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(&id)?;
        entry.tick = tick;
        Some(&entry.data)
    }

    pub fn insert(&mut self, id: ItemId, mtime: Option<i64>, data: ThumbData) {
        if matches!(data, ThumbData::Unavailable) {
            return;
        }
        if let Some(prev) = self.entries.get(&id) {
            if prev.mtime == mtime && keep_higher_res(&prev.data, &data) {
                return;
            }
        }
        if let Some(prev) = self.entries.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes);
        }
        let bytes = data.byte_len();
        self.tick = self.tick.wrapping_add(1);
        self.total_bytes += bytes;
        self.entries.insert(
            id,
            CacheEntry {
                mtime,
                data,
                bytes,
                tick: self.tick,
            },
        );
        self.evict();
    }

    pub fn invalidate(&mut self, id: ItemId) {
        if let Some(removed) = self.entries.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        }
    }

    fn evict(&mut self) {
        while self.entries.len() > CACHE_MAX_ENTRIES
            || self.total_bytes > CACHE_MAX_BYTES
        {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.tick)
                .map(|(k, _)| *k);
            let Some(key) = oldest else {
                break;
            };
            if let Some(removed) = self.entries.remove(&key) {
                self.total_bytes =
                    self.total_bytes.saturating_sub(removed.bytes);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThumbRequest {
    pub position: u32,
    pub item_id: ItemId,
    pub mtime: Option<i64>,
    pub generation: u64,
    pub target_px: i32,
    pub source: ThumbSource,
}

#[derive(Clone, Debug)]
pub struct ThumbResult {
    pub position: u32,
    pub item_id: ItemId,
    pub mtime: Option<i64>,
    pub generation: u64,
    pub data: ThumbData,
}

#[derive(Default)]
pub struct ThumbQueueState {
    pub generation: u64,
    pub visible_range: Option<(u32, u32)>,
    pub pending: BTreeMap<u32, ThumbRequest>,
    pub shutdown: bool,
}

/// Pop the highest-priority pending request matching the current generation:
/// 1) smallest position inside `visible_range`
/// 2) nearest position below `visible_range`
/// 3) nearest position above `visible_range`
pub fn pop_next_request(state: &mut ThumbQueueState) -> Option<ThumbRequest> {
    let gen = state.generation;
    state.pending.retain(|_, req| req.generation == gen);
    if state.pending.is_empty() {
        return None;
    }
    let key = match state.visible_range {
        Some((start, end)) => state
            .pending
            .range(start..=end)
            .next()
            .map(|(k, _)| *k)
            .or_else(|| {
                state
                    .pending
                    .range((end.saturating_add(1))..)
                    .next()
                    .map(|(k, _)| *k)
            })
            .or_else(|| {
                state.pending.range(..start).next_back().map(|(k, _)| *k)
            }),
        None => state.pending.keys().next().copied(),
    }?;
    state.pending.remove(&key)
}

struct SharedQueue {
    state: Mutex<ThumbQueueState>,
    wake: Condvar,
}

pub struct ThumbWorker {
    shared: Arc<SharedQueue>,
    handle: Option<JoinHandle<()>>,
}

impl ThumbWorker {
    pub fn with_sink<F>(mut sink: F) -> Self
    where
        F: FnMut(ThumbResult) + Send + 'static,
    {
        let shared = Arc::new(SharedQueue {
            state: Mutex::new(ThumbQueueState::default()),
            wake: Condvar::new(),
        });
        let worker_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("thumb-worker".into())
            .spawn(move || worker_loop(&worker_shared, &mut sink))
            .expect("thumb worker thread must spawn");
        Self {
            shared,
            handle: Some(handle),
        }
    }

    pub fn enqueue(&self, req: ThumbRequest) {
        let Ok(mut state) = self.shared.state.lock() else {
            return;
        };
        if req.generation != state.generation || state.shutdown {
            return;
        }
        state.pending.insert(req.position, req);
        self.shared.wake.notify_one();
    }

    pub fn cancel(&self, position: u32) {
        let Ok(mut state) = self.shared.state.lock() else {
            return;
        };
        state.pending.remove(&position);
    }

    pub fn set_visible_range(&self, range: Option<(u32, u32)>) {
        let Ok(mut state) = self.shared.state.lock() else {
            return;
        };
        state.visible_range = range;
        self.shared.wake.notify_one();
    }

    pub fn bump_generation(&self) -> u64 {
        let Ok(mut state) = self.shared.state.lock() else {
            return 0;
        };
        state.generation = state.generation.wrapping_add(1);
        state.pending.clear();
        state.generation
    }
}

impl Drop for ThumbWorker {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.shutdown = true;
            state.pending.clear();
            self.shared.wake.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            // Best-effort join during teardown.
            let _ = handle.join();
        }
    }
}

fn worker_loop(shared: &SharedQueue, sink: &mut impl FnMut(ThumbResult)) {
    loop {
        let req = {
            let Ok(mut state) = shared.state.lock() else {
                return;
            };
            loop {
                if state.shutdown {
                    return;
                }
                if let Some(req) = pop_next_request(&mut state) {
                    break req;
                }
                let Ok(guard) = shared.wake.wait(state) else {
                    return;
                };
                state = guard;
            }
        };
        let data = load_thumb(&req.source, req.target_px);
        let current_gen = shared
            .state
            .lock()
            .map(|s| s.generation)
            .unwrap_or(req.generation);
        if current_gen != req.generation {
            continue;
        }
        sink(ThumbResult {
            position: req.position,
            item_id: req.item_id,
            mtime: req.mtime,
            generation: req.generation,
            data,
        });
    }
}
