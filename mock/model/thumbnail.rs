use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use relm4::gtk::gdk_pixbuf::Pixbuf;
use ttfm::types::ItemId;
use ttfm::{Item, ItemKind};

use super::preview::{
    decode_utf8_prefix, is_gztext, is_image_path, read_directory_preview,
    DirEntryPreview, PreviewContent,
};
use super::tags::{is_dir, item_path};
use super::view_prefs::cache_satisfies;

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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;
    use std::time::Duration;

    use relm4::gtk::gdk_pixbuf::{Colorspace, Pixbuf};
    use ttfm::types::{FileTimestamp, ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    use super::{
        decode_image_thumb, load_dir_thumb, load_gztext_thumb, load_text_thumb,
        pop_next_request, thumb_source_for, ThumbCache, ThumbData,
        ThumbQueueState, ThumbRequest, ThumbSource, ThumbWorker,
        DIR_THUMB_LIMIT, TEXT_THUMB_BYTES, TEXT_THUMB_LINES,
    };
    use crate::test_support::TempHome;

    fn req(pos: u32, gen: u64) -> ThumbRequest {
        ThumbRequest {
            position: pos,
            item_id: ItemId::Stored(pos as i64 + 1),
            mtime: None,
            generation: gen,
            target_px: 256,
            source: ThumbSource::None,
        }
    }

    fn write_png(path: &std::path::Path, w: i32, h: i32) {
        let pb = Pixbuf::new(Colorspace::Rgb, true, 8, w, h).unwrap();
        pb.fill(0x2266_aaff);
        pb.savev(path, "png", &[]).unwrap();
    }

    #[test]
    fn queue_prioritizes_visible_top_to_bottom_and_updates_on_scroll() {
        let mut state = ThumbQueueState {
            generation: 1,
            visible_range: Some((10, 14)),
            ..Default::default()
        };
        for pos in [2, 13, 11, 16, 8] {
            state.pending.insert(pos, req(pos, 1));
        }
        state.pending.insert(10, req(10, 0));

        assert_eq!(pop_next_request(&mut state).unwrap().position, 11);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 13);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 16);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 8);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 2);
        assert!(pop_next_request(&mut state).is_none());
    }

    #[test]
    fn cache_serves_downscales_misses_upscales_and_respects_mtime() {
        let mut cache = ThumbCache::default();
        let id = ItemId::Stored(7);
        cache.insert(
            id,
            Some(100),
            ThumbData::RgbaImage {
                width: 512,
                height: 384,
                pixels: vec![0; 512 * 384 * 4],
                rowstride: 512 * 4,
                max_dim: 512,
                is_original: false,
            },
        );
        assert!(cache.get(id, Some(100), 256).is_some());
        assert!(cache.get(id, Some(100), 512).is_some());
        assert!(cache.get(id, Some(100), 768).is_none());
        assert!(cache.get(id, Some(101), 256).is_none());

        cache.insert(
            id,
            Some(100),
            ThumbData::RgbaImage {
                width: 256,
                height: 192,
                pixels: vec![0; 256 * 192 * 4],
                rowstride: 256 * 4,
                max_dim: 256,
                is_original: false,
            },
        );
        assert!(cache.get(id, Some(100), 512).is_some());

        let small_id = ItemId::Stored(8);
        cache.insert(
            small_id,
            None,
            ThumbData::RgbaImage {
                width: 64,
                height: 48,
                pixels: vec![0; 64 * 48 * 4],
                rowstride: 64 * 4,
                max_dim: 64,
                is_original: true,
            },
        );
        assert!(cache.get(small_id, None, 1024).is_some());
    }

    #[test]
    fn decoders_scale_large_images_preserve_small_images_and_read_snippets() {
        let dir = TempHome::new("thumb-decoders");
        let big = dir.join("big.png");
        let small = dir.join("small.png");
        write_png(&big, 800, 400);
        write_png(&small, 96, 64);

        match decode_image_thumb(&big, 256) {
            ThumbData::RgbaImage {
                width,
                height,
                is_original,
                ..
            } => {
                assert!(!is_original);
                assert_eq!(width, 256);
                assert_eq!(height, 128);
            }
            other => panic!("unexpected: {other:?}"),
        }

        match decode_image_thumb(&small, 512) {
            ThumbData::RgbaImage {
                width,
                height,
                is_original,
                ..
            } => {
                assert!(is_original);
                assert_eq!(width, 96);
                assert_eq!(height, 64);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let txt = dir.join("lines.txt");
        let body: String = (0..60).map(|i| format!("line {i}\n")).collect();
        fs::write(&txt, body).unwrap();
        match load_text_thumb(&txt) {
            ThumbData::TextSnippet { lines, truncated } => {
                assert_eq!(lines.len(), TEXT_THUMB_LINES);
                assert!(truncated);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let sub = dir.join("sub");
        fs::create_dir_all(&sub).unwrap();
        for i in 0..12 {
            fs::write(sub.join(format!("f{i}.txt")), "x").unwrap();
        }
        match load_dir_thumb(&sub) {
            ThumbData::DirSnippet { entries, truncated } => {
                assert_eq!(entries.len(), DIR_THUMB_LIMIT);
                assert!(truncated);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let gz = dir.join("memo.txt.gz");
        crate::test_support::write_gz(&gz, "alpha\nbeta");
        match load_gztext_thumb(&gz) {
            ThumbData::TextSnippet { lines, truncated } => {
                assert_eq!(lines, vec!["alpha", "beta"]);
                assert!(!truncated);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let big_gz = dir.join("big.txt.gz");
        let big_body = "あ".repeat(TEXT_THUMB_BYTES);
        crate::test_support::write_gz(&big_gz, &big_body);
        match load_gztext_thumb(&big_gz) {
            ThumbData::TextSnippet { truncated, .. } => assert!(truncated),
            other => panic!("unexpected: {other:?}"),
        }

        let mut gz_item = Item::new_empty(ItemId::Stored(11), ItemKind::File);
        gz_item.tags.push(
            TypedTag::new(SType::Itemfile, gz.to_string_lossy().as_ref()),
            Origin::File,
        );
        gz_item
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);
        assert_eq!(
            thumb_source_for(&gz_item),
            ThumbSource::TextFile {
                path: gz,
                mtime: None,
                is_gz: true,
            }
        );

        let generic = Item::new_empty(ItemId::Stored(12), ItemKind::Item);
        assert_eq!(thumb_source_for(&generic), ThumbSource::None);

        let mut item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        item.intrinsic.mtime = Some(FileTimestamp(42));
        item.tags.push(
            TypedTag::new(SType::Parentdir, dir.to_string_lossy().as_ref()),
            Origin::Builtin,
        );
        item.tags
            .push(TypedTag::new(SType::Filename, "big.png"), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, "big.png"), Origin::Builtin);
        assert_eq!(
            thumb_source_for(&item),
            ThumbSource::Image {
                path: big,
                mtime: Some(42)
            }
        );
    }

    #[test]
    fn worker_runs_serially_and_jumps_to_updated_visible_range() {
        let (tx, rx) = mpsc::channel();
        let worker = ThumbWorker::with_sink(move |res| {
            let _ = tx.send(res.position);
        });
        worker.set_visible_range(Some((0, 2)));
        for pos in [2, 0, 1, 20, 21] {
            worker.enqueue(req(pos, 0));
        }
        let first = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(first, 0);
        worker.set_visible_range(Some((20, 22)));

        let mut rest = Vec::new();
        for _ in 0..4 {
            rest.push(rx.recv_timeout(Duration::from_secs(1)).unwrap());
        }
        assert!(rest.contains(&20) && rest.contains(&21));
    }
}
