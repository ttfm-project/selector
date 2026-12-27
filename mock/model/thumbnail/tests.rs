use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use relm4::gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use ttfm::types::{FileTimestamp, ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TypedTag};

use super::{
    decode_image_thumb, load_dir_thumb, load_gztext_thumb, load_text_thumb,
    pop_next_request, thumb_source_for, ThumbCache, ThumbData, ThumbQueueState,
    ThumbRequest, ThumbSource, ThumbWorker, DIR_THUMB_LIMIT, TEXT_THUMB_BYTES,
    TEXT_THUMB_LINES,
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
