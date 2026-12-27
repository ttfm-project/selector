use std::fs;
use std::path::Path;

use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TypedTag};

use super::{
    clamp_text_font_size, decode_utf8_prefix, default_large_text_wrap,
    fit_image_scale, focus_nav_for, focus_wheel_step, format_zoom_label,
    has_long_line, highlight_source_text, is_image_path, is_in_side_nav_zone,
    is_near_viewer_edge, item_editability, line_number_digits,
    load_full_editable_text, load_preview, read_directory_preview,
    read_text_preview, side_nav_height, side_nav_vertical_bounds,
    step_focus_id, step_image_zoom, step_image_zoom_from, step_text_font_size,
    zoom_around_point, DirEntryPreview, Editability, FocusNav,
    FocusPreviewMode, ImageZoom, PreviewContent, PreviewKind,
    HIGHLIGHT_MAX_LINE_BYTES, SIDE_NAV_HEIGHT_RATIO, SIDE_NAV_MIN_HEIGHT,
    TEXT_FONT_SIZE_DEFAULT, TEXT_FONT_SIZE_MAX, TEXT_FONT_SIZE_MIN,
    TEXT_INITIAL_BYTES, WRAP_AUTO_OFF_TOTAL_BYTES,
};
use crate::test_support::{write_gz, TempHome};

fn file_item(id: i64, dir: &str, name: &str, is_dir: bool) -> Item {
    let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::File);
    item.tags
        .push(TypedTag::new(SType::Parentdir, dir), Origin::Builtin);
    item.tags
        .push(TypedTag::new(SType::Filename, name), Origin::File);
    item.tags
        .push(TypedTag::new(SType::Name, name), Origin::Builtin);
    if is_dir {
        item.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
    }
    item
}

#[test]
fn preview_kind_keys_and_mode_metadata() {
    assert_eq!(PreviewKind::Image.key(), "image");
    assert_eq!(PreviewKind::Text.key(), "text");
    assert_eq!(PreviewKind::Directory.key(), "directory");
    assert_eq!(PreviewKind::ALL.len(), 3);
    assert_eq!(FocusPreviewMode::default(), FocusPreviewMode::Medium);
    assert_eq!(FocusPreviewMode::Medium.toggled(), FocusPreviewMode::Large);
    assert_eq!(FocusPreviewMode::Large.toggled(), FocusPreviewMode::Medium);
    assert_eq!(FocusPreviewMode::Medium.tooltip(), "通常プレビューへ戻す");
    assert_eq!(FocusPreviewMode::Large.tooltip(), "大プレビューで表示");
}

#[test]
fn is_image_path_detects_supported_extensions_case_insensitively() {
    assert!(is_image_path("a/cat.PNG".as_ref()));
    assert!(is_image_path("a/sea.jpeg".as_ref()));
    assert!(is_image_path("a/icon.webp".as_ref()));
    assert!(!is_image_path("a/notes.txt".as_ref()));
    assert!(!is_image_path("a/noext".as_ref()));
}

#[test]
fn decode_utf8_prefix_rejects_binary_and_trims_truncated_char() {
    assert_eq!(decode_utf8_prefix(b"abc\0def", false), None);
    let raw = "あいう".as_bytes();
    let cut = &raw[..4];
    assert_eq!(decode_utf8_prefix(cut, true), Some("あ".to_string()));
    assert_eq!(decode_utf8_prefix(cut, false), None);
}

#[test]
fn read_text_preview_respects_limit_and_reports_truncation() {
    let dir = TempHome::new("preview-text");
    let path = dir.join("sample.txt");
    fs::write(&path, "hello world!").unwrap();

    let part = read_text_preview(&path, 5).unwrap();
    assert_eq!(
        part,
        PreviewContent::Text {
            text: "hello".to_string(),
            source_path: Some(path.clone()),
            loaded_bytes: 5,
            total_bytes: 12,
            truncated: true,
        }
    );

    let full = read_text_preview(&path, 32).unwrap();
    assert_eq!(
        full,
        PreviewContent::Text {
            text: "hello world!".to_string(),
            source_path: Some(path),
            loaded_bytes: 12,
            total_bytes: 12,
            truncated: false,
        }
    );
}

#[test]
fn read_directory_preview_sorts_dirs_first_and_truncates() {
    let dir = TempHome::new("preview-dir");
    fs::create_dir_all(dir.join("zeta_dir")).unwrap();
    fs::create_dir_all(dir.join("alpha_dir")).unwrap();
    fs::write(dir.join("beta.txt"), "b").unwrap();
    fs::write(dir.join("alpha.txt"), "a").unwrap();

    let all = read_directory_preview(&dir, 10).unwrap();
    assert_eq!(
        all,
        PreviewContent::Directory {
            entries: vec![
                DirEntryPreview {
                    name: "alpha_dir".into(),
                    is_dir: true,
                },
                DirEntryPreview {
                    name: "zeta_dir".into(),
                    is_dir: true,
                },
                DirEntryPreview {
                    name: "alpha.txt".into(),
                    is_dir: false,
                },
                DirEntryPreview {
                    name: "beta.txt".into(),
                    is_dir: false,
                },
            ],
            truncated: false,
        }
    );

    let capped = read_directory_preview(&dir, 2).unwrap();
    assert_eq!(
        capped,
        PreviewContent::Directory {
            entries: vec![
                DirEntryPreview {
                    name: "alpha_dir".into(),
                    is_dir: true,
                },
                DirEntryPreview {
                    name: "zeta_dir".into(),
                    is_dir: true,
                },
            ],
            truncated: true,
        }
    );
}

#[test]
fn load_preview_dispatches_file_note_dir_and_missing() {
    let dir = TempHome::new("preview-load");
    let dir_str = dir.to_string_lossy().to_string();
    fs::write(dir.join("pic.png"), b"png").unwrap();
    fs::write(dir.join("doc.md"), "line1\nline2").unwrap();
    fs::write(dir.join("bin.dat"), [0u8, 1, 2]).unwrap();

    let img = file_item(1, &dir_str, "pic.png", false);
    assert_eq!(
        load_preview(&img),
        PreviewContent::Image {
            path: dir.join("pic.png")
        }
    );

    let txt = file_item(2, &dir_str, "doc.md", false);
    assert_eq!(load_preview(&txt).kind(), Some(PreviewKind::Text));

    let bin = file_item(3, &dir_str, "bin.dat", false);
    assert_eq!(load_preview(&bin), PreviewContent::None);

    let missing = file_item(4, &dir_str, "gone.txt", false);
    assert_eq!(load_preview(&missing), PreviewContent::None);

    let plain_item = Item::new_empty(ItemId::Stored(5), ItemKind::Item);
    assert_eq!(load_preview(&plain_item), PreviewContent::None);

    let gz_path = dir.join("memo.txt.gz");
    write_gz(&gz_path, "メモ本文");
    let mut gz_item = Item::new_empty(ItemId::Stored(7), ItemKind::File);
    gz_item.tags.push(
        TypedTag::new(SType::Itemfile, gz_path.to_string_lossy().as_ref()),
        Origin::File,
    );
    gz_item
        .tags
        .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);
    assert_eq!(
        load_preview(&gz_item),
        PreviewContent::Text {
            text: "メモ本文".to_string(),
            source_path: None,
            loaded_bytes: "メモ本文".len(),
            total_bytes: "メモ本文".len(),
            truncated: false,
        }
    );

    let tag_item = Item::new_empty(ItemId::Stored(6), ItemKind::Tag);
    assert_eq!(load_preview(&tag_item), PreviewContent::None);
}

#[test]
fn focus_nav_and_step_handle_boundaries_and_stacks() {
    let a = file_item(1, "/tmp", "a", false);
    let b = file_item(2, "/tmp", "b", false);
    let c = file_item(3, "/tmp", "c", false);
    let items = vec![a.clone(), b.clone(), c.clone()];

    let nav_more =
        focus_nav_for(&items, std::slice::from_ref(&c), true).unwrap();
    assert_eq!(
        nav_more,
        FocusNav {
            index: 2,
            total: 3,
            has_more: true
        }
    );
    assert_eq!(nav_more.format_pos(), "3 / 3+");
    assert!(nav_more.has_next());

    let nav_first_more =
        focus_nav_for(&items, std::slice::from_ref(&a), true).unwrap();
    assert!(!nav_first_more.has_prev());
    assert!(nav_first_more.has_next());

    let nav_done =
        focus_nav_for(&items, std::slice::from_ref(&a), false).unwrap();
    assert_eq!(nav_done.format_pos(), "1 / 3");
    assert!(nav_done.has_prev());
    assert!(nav_done.has_next());

    assert_eq!(focus_nav_for(&items, &[a.clone(), b.clone()], false), None);
    assert_eq!(
        focus_nav_for(std::slice::from_ref(&a), &[a.clone()], false),
        None
    );

    assert_eq!(
        step_focus_id(&items, std::slice::from_ref(&a), -1, true),
        None
    );
    assert_eq!(
        step_focus_id(&items, std::slice::from_ref(&a), -1, false),
        Some(ItemId::Stored(3))
    );
    assert_eq!(
        step_focus_id(&items, std::slice::from_ref(&c), 1, false),
        Some(ItemId::Stored(1))
    );
    assert_eq!(
        step_focus_id(&items, std::slice::from_ref(&c), 1, true),
        None
    );
    assert_eq!(
        step_focus_id(&items, &[b], 1, true),
        Some(ItemId::Stored(3))
    );
}

#[test]
fn zoom_and_line_digit_helpers_clamp_and_format() {
    assert_eq!(format_zoom_label(ImageZoom::AutoFit), "自動");
    assert_eq!(format_zoom_label(ImageZoom::FitFill), "フィット");
    let z1 = step_image_zoom(ImageZoom::AutoFit, 1.25);
    assert_eq!(format_zoom_label(z1), "125%");
    let z_fit = step_image_zoom_from(ImageZoom::AutoFit, 0.4, 1.25);
    assert_eq!(format_zoom_label(z_fit), "50%");
    let z_fill = step_image_zoom_from(ImageZoom::FitFill, 2.0, 1.25);
    assert_eq!(format_zoom_label(z_fill), "250%");
    let zmax = step_image_zoom(ImageZoom::Scale(60.0), 2.0);
    assert_eq!(format_zoom_label(zmax), "6400%");
    let zmin = step_image_zoom(ImageZoom::Scale(0.12), 0.5);
    assert_eq!(format_zoom_label(zmin), "10%");

    assert_eq!(fit_image_scale(128.0, 96.0, 520.0, 320.0, false), 1.0);
    assert!(
        (fit_image_scale(128.0, 96.0, 640.0, 480.0, true) - 5.0).abs() < 1e-9
    );
    assert!(
        (fit_image_scale(1000.0, 500.0, 500.0, 400.0, true) - 0.5).abs() < 1e-9
    );
    assert_eq!(fit_image_scale(0.0, 100.0, 500.0, 400.0, true), 1.0);

    let pan =
        zoom_around_point(1.0, 2.0, (0.0, 0.0), (150.0, 100.0), (100.0, 100.0));
    assert_eq!(pan, (-50.0, 0.0));

    assert!(is_near_viewer_edge(10.0, 300.0, 800.0, 600.0));
    assert!(is_near_viewer_edge(750.0, 300.0, 800.0, 600.0));
    assert!(is_near_viewer_edge(400.0, 20.0, 800.0, 600.0));
    assert!(is_near_viewer_edge(400.0, 560.0, 800.0, 600.0));
    assert!(!is_near_viewer_edge(400.0, 300.0, 800.0, 600.0));

    assert_eq!(line_number_digits(1), 2);
    assert_eq!(line_number_digits(99), 2);
    assert_eq!(line_number_digits(100), 3);
    assert_eq!(line_number_digits(10000), 5);
}

#[test]
fn text_font_size_and_wheel_nav_helpers_behave_as_expected() {
    assert_eq!(clamp_text_font_size(2), TEXT_FONT_SIZE_MIN);
    assert_eq!(clamp_text_font_size(99), TEXT_FONT_SIZE_MAX);
    assert_eq!(clamp_text_font_size(16), 16);
    assert_eq!(step_text_font_size(TEXT_FONT_SIZE_DEFAULT, 2), 15);
    assert_eq!(
        step_text_font_size(TEXT_FONT_SIZE_MIN, -3),
        TEXT_FONT_SIZE_MIN
    );
    assert_eq!(
        step_text_font_size(TEXT_FONT_SIZE_MAX, 3),
        TEXT_FONT_SIZE_MAX
    );

    assert_eq!(focus_wheel_step(0.0), None);
    assert_eq!(focus_wheel_step(1.0), Some(1));
    assert_eq!(focus_wheel_step(-0.5), Some(-1));

    assert_eq!(SIDE_NAV_HEIGHT_RATIO, 0.33);
    assert_eq!(SIDE_NAV_MIN_HEIGHT, 64);
    assert_eq!(side_nav_height(0), 0);
    assert_eq!(side_nav_height(-10), 0);
    assert_eq!(side_nav_height(40), 40);
    assert_eq!(side_nav_height(100), 64);
    assert_eq!(side_nav_height(400), 132);
    assert_eq!(side_nav_height(600), 198);
    assert_eq!(side_nav_height(800), 264);

    assert_eq!(side_nav_vertical_bounds(0.0), (0.0, 0.0));
    assert_eq!(side_nav_vertical_bounds(600.0), (201.0, 399.0));
    assert_eq!(side_nav_vertical_bounds(100.0), (18.0, 82.0));

    assert!(is_in_side_nav_zone(20.0, 300.0, 800.0, 600.0));
    assert!(is_in_side_nav_zone(760.0, 300.0, 800.0, 600.0));
    assert!(is_in_side_nav_zone(20.0, 201.0, 800.0, 600.0));
    assert!(is_in_side_nav_zone(760.0, 399.0, 800.0, 600.0));
    assert!(!is_in_side_nav_zone(20.0, 150.0, 800.0, 600.0));
    assert!(!is_in_side_nav_zone(760.0, 450.0, 800.0, 600.0));
    assert!(!is_in_side_nav_zone(400.0, 300.0, 800.0, 600.0));
    assert!(!is_in_side_nav_zone(20.0, 20.0, 800.0, 600.0));
    assert!(!is_in_side_nav_zone(760.0, 580.0, 800.0, 600.0));
    assert!(!is_in_side_nav_zone(10.0, 10.0, 0.0, 0.0));
}

#[test]
fn highlight_source_text_spans_use_char_offsets_for_code_only() {
    let rust = "fn main() {\n    // 日本語コメント\n    let x = \"abc\";\n}";
    let total = rust.chars().count();
    let spans = highlight_source_text(rust, Some(Path::new("main.rs")));
    assert!(!spans.is_empty());
    for span in &spans {
        assert!(span.start_char < span.end_char);
        assert!(span.end_char <= total);
    }
    let distinct: std::collections::BTreeSet<_> =
        spans.iter().map(|s| s.fg).collect();
    assert!(distinct.len() >= 3, "{distinct:?}");

    let toml = "[package]\nname = \"selector\"\n";
    assert!(
        !highlight_source_text(toml, Some(Path::new("Cargo.toml"))).is_empty()
    );

    let md = "# 見出し\n- 項目 `code`\n";
    assert!(!highlight_source_text(md, Some(Path::new("README.md"))).is_empty());

    assert!(highlight_source_text("plain", None).is_empty());
    assert!(
        highlight_source_text("plain", Some(Path::new("note.txt"))).is_empty()
    );
}

#[test]
fn long_line_safety_guards_wrap_highlight_and_large_notes() {
    let one_long = "x".repeat(HIGHLIGHT_MAX_LINE_BYTES + 200);
    assert!(has_long_line(&one_long, HIGHLIGHT_MAX_LINE_BYTES));
    assert!(default_large_text_wrap(&one_long));

    let many_short = "fn f() {}\n".repeat(2000);
    assert!(many_short.len() >= WRAP_AUTO_OFF_TOTAL_BYTES);
    assert!(default_large_text_wrap(&many_short));

    let big_with_long = format!("{many_short}{one_long}");
    assert!(!default_large_text_wrap(&big_with_long));

    let prefix = "fn a() {}\n";
    let suffix = "let y = 1;\n";
    let mixed = format!("{prefix}{one_long}\n{suffix}");
    let spans = highlight_source_text(&mixed, Some(Path::new("a.rs")));
    let long_start = prefix.chars().count();
    let long_end = long_start + one_long.chars().count() + 1;
    assert!(spans.iter().any(|s| s.end_char <= long_start));
    assert!(spans.iter().any(|s| s.start_char >= long_end));
    assert!(spans
        .iter()
        .all(|s| s.end_char <= long_start || s.start_char >= long_end));

    let dir = TempHome::new("preview-large-gztext");
    let gz_path = dir.join("large.txt.gz");
    let body = "あ".repeat(12_000);
    let total = body.len();
    assert!(total > TEXT_INITIAL_BYTES);
    write_gz(&gz_path, &body);
    let mut gz_item = Item::new_empty(ItemId::Stored(77), ItemKind::File);
    gz_item.tags.push(
        TypedTag::new(SType::Itemfile, gz_path.to_string_lossy().as_ref()),
        Origin::File,
    );
    gz_item
        .tags
        .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);
    let PreviewContent::Text {
        text,
        source_path,
        loaded_bytes,
        total_bytes,
        truncated,
    } = load_preview(&gz_item)
    else {
        panic!("gztext itemfile must load as text");
    };
    assert!(source_path.is_none());
    assert!(loaded_bytes <= TEXT_INITIAL_BYTES);
    assert_eq!(text.len(), loaded_bytes);
    assert_eq!(total_bytes, total);
    assert!(truncated);
}

#[test]
fn item_editability_and_load_full_text_handle_item_gztext_and_binary() {
    let item = Item::new_empty(ItemId::Stored(1), ItemKind::Item);
    assert_eq!(item_editability(&item), Editability::Editable);
    assert_eq!(load_full_editable_text(&item).unwrap(), "");

    let volatile = Item::new_empty(ItemId::Volatile(1), ItemKind::Item);
    assert_eq!(item_editability(&volatile), Editability::NotApplicable);

    let mut bin = Item::new_empty(ItemId::Stored(2), ItemKind::File);
    bin.tags.push(
        TypedTag::new(SType::Itemfile, "/tmp/slot.bin"),
        Origin::Builtin,
    );
    bin.tags.push(
        TypedTag::new(SType::ItemfileType, "binary"),
        Origin::Builtin,
    );
    assert!(matches!(item_editability(&bin), Editability::ReadOnly(_)));
}
