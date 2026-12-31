mod preview_model_tests {
    use std::fs;
    use std::path::Path;

    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    use super::super::preview::{
        clamp_text_font_size, decode_utf8_prefix, default_large_text_wrap,
        fit_image_scale, focus_nav_for, focus_wheel_step, format_zoom_label,
        has_long_line, highlight_source_text, is_image_path,
        is_in_side_nav_zone, is_near_viewer_edge, item_editability,
        line_number_digits, load_full_editable_text, load_preview,
        load_preview_with_editability, read_directory_preview,
        read_text_preview, side_nav_height, side_nav_vertical_bounds,
        step_focus_id, step_image_zoom, step_image_zoom_from,
        step_text_font_size, warmup_syntax_highlighter, zoom_around_point,
        DirEntryPreview, Editability, FocusNav, FocusPreviewMode, ImageZoom,
        PreviewContent, PreviewKind, HIGHLIGHT_MAX_LINE_BYTES,
        INLINE_EDIT_MAX_BYTES, SIDE_NAV_HEIGHT_RATIO, SIDE_NAV_MIN_HEIGHT,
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
    fn focus_item_render_key_ignores_custom_tags_and_rank() {
        let mut a = file_item(1, "/tmp", "README.md", false);
        a.rank = 1_000;
        let k1 = super::super::FocusItemRenderKey::from_item(&a);

        let mut b = a.clone();
        b.rank = 5_000;
        b.tags.push(TypedTag::new("project", "alpha"), Origin::User);
        b.tags
            .push(TypedTag::new("selector_rank_boost", "4000"), Origin::User);
        let k2 = super::super::FocusItemRenderKey::from_item(&b);
        assert_eq!(k1, k2);

        let mut c = b.clone();
        c.tags
            .push(TypedTag::new(SType::Name, "Renamed.md"), Origin::User);
        let k3 = super::super::FocusItemRenderKey::from_item(&c);
        assert_ne!(k1, k3);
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
            (fit_image_scale(128.0, 96.0, 640.0, 480.0, true) - 5.0).abs()
                < 1e-9
        );
        assert!(
            (fit_image_scale(1000.0, 500.0, 500.0, 400.0, true) - 0.5).abs()
                < 1e-9
        );
        assert_eq!(fit_image_scale(0.0, 100.0, 500.0, 400.0, true), 1.0);

        let pan = zoom_around_point(
            1.0,
            2.0,
            (0.0, 0.0),
            (150.0, 100.0),
            (100.0, 100.0),
        );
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
        let rust =
            "fn main() {\n    // 日本語コメント\n    let x = \"abc\";\n}";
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
        assert!(!highlight_source_text(toml, Some(Path::new("Cargo.toml")))
            .is_empty());

        let md = "# 見出し\n- 項目 `code`\n";
        assert!(
            !highlight_source_text(md, Some(Path::new("README.md"))).is_empty()
        );

        assert!(highlight_source_text("plain", None).is_empty());
        assert!(highlight_source_text("plain", Some(Path::new("note.txt")))
            .is_empty());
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

    #[test]
    fn warmup_syntax_highlighter_is_idempotent_and_enables_highlighting() {
        warmup_syntax_highlighter();
        warmup_syntax_highlighter();
        let spans =
            highlight_source_text("fn main() {}", Some(Path::new("a.rs")));
        assert!(!spans.is_empty());
    }

    #[test]
    fn highlight_source_text_cancellable_aborts_when_cancelled() {
        use std::cell::Cell;

        let checks = Cell::new(0_usize);
        let src = "# Heading\n\n- item 1\n- item 2\n";
        let aborted = super::super::preview::highlight_source_text_cancellable(
            src,
            Some(Path::new("README.md")),
            || {
                let n = checks.get();
                checks.set(n + 1);
                // Allow initial check and first line, cancel on line 2.
                n >= 2
            },
        );
        assert!(aborted.is_none());
        assert_eq!(checks.get(), 3);
    }

    #[test]
    fn highlight_mailbox_latest_wins_drops_superseded_requests() {
        use std::cell::RefCell;
        use std::path::PathBuf;
        use std::rc::Rc;
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        let mb = super::super::preview::HighlightMailbox::default();
        let mut rxs = Vec::new();
        for idx in 0..8 {
            let (reply, rx) = relm4::channel();
            mb.submit(
                format!("# Title {idx}\n"),
                PathBuf::from("README.md"),
                true,
                reply,
            );
            rxs.push(rx);
        }
        assert_eq!(mb.latest_gen.load(Ordering::Relaxed), 8);
        let latest = mb.pending.lock().unwrap().latest.take().unwrap();
        assert_eq!(latest.generation, 8);
        assert_eq!(latest.text, "# Title 7\n");
        assert!(!mb.is_superseded(8));
        assert!(mb.is_superseded(7));

        let last_rx = rxs.pop().unwrap();
        drop(latest);
        crate::on_gtk_thread(move || {
            let main = relm4::gtk::glib::MainContext::default();
            for (idx, rx) in rxs.into_iter().enumerate() {
                let closed = Rc::new(RefCell::new(None));
                let slot = closed.clone();
                main.spawn_local(async move {
                    *slot.borrow_mut() = Some(rx.recv().await);
                });
                assert!(
                    crate::pump_until(Duration::from_millis(200), || {
                        closed.borrow().is_some()
                    }),
                    "superseded receiver {idx} must close immediately"
                );
                assert_eq!(*closed.borrow(), Some(None));
            }
            drop(last_rx);

            let live_rx = super::super::preview::request_highlight_source_text(
                "# Live\n\n- **ok**\n".to_string(),
                PathBuf::from("README.md"),
            )
            .expect("live highlight receiver");
            let got = Rc::new(RefCell::new(None));
            let slot = got.clone();
            main.spawn_local(async move {
                *slot.borrow_mut() = Some(live_rx.recv().await);
            });
            assert!(crate::pump_until(Duration::from_secs(5), || {
                got.borrow().is_some()
            }));
            let spans = got.borrow().clone().flatten().expect("spans");
            assert!(!spans.is_empty());
        });
    }

    #[test]
    fn load_preview_with_editability_matches_individual_functions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempHome::new("preview-with-editability");
        let dir_str = dir.to_string_lossy().to_string();

        let txt_path = dir.join("note.txt");
        fs::write(&txt_path, "hello world\n").unwrap();
        let txt_item = file_item(1, &dir_str, "note.txt", false);

        let ro_path = dir.join("readonly.txt");
        fs::write(&ro_path, "read only\n").unwrap();
        fs::set_permissions(&ro_path, fs::Permissions::from_mode(0o444))
            .unwrap();
        let ro_item = file_item(2, &dir_str, "readonly.txt", false);

        let big_path = dir.join("big.txt");
        let big_body = "a".repeat(INLINE_EDIT_MAX_BYTES + 128);
        fs::write(&big_path, &big_body).unwrap();
        let big_item = file_item(3, &dir_str, "big.txt", false);

        let bin_raw_path = dir.join("raw.dat");
        fs::write(&bin_raw_path, b"abc\0def").unwrap();
        let bin_raw_item = file_item(4, &dir_str, "raw.dat", false);

        let bin_slot_path = dir.join("slot.bin");
        fs::write(&bin_slot_path, b"plain").unwrap();
        let mut bin_slot_item =
            Item::new_empty(ItemId::Stored(5), ItemKind::File);
        bin_slot_item.tags.push(
            TypedTag::new(
                SType::Itemfile,
                bin_slot_path.to_string_lossy().as_ref(),
            ),
            Origin::Builtin,
        );
        bin_slot_item.tags.push(
            TypedTag::new(SType::ItemfileType, "binary"),
            Origin::Builtin,
        );

        let gz_path = dir.join("note.gz");
        write_gz(&gz_path, "compressed text");
        let mut gz_item = Item::new_empty(ItemId::Stored(6), ItemKind::File);
        gz_item.tags.push(
            TypedTag::new(SType::Itemfile, gz_path.to_string_lossy().as_ref()),
            Origin::File,
        );
        gz_item
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);

        let bad_gz_path = dir.join("bad.gz");
        fs::write(&bad_gz_path, b"not gzip").unwrap();
        let mut bad_gz_item =
            Item::new_empty(ItemId::Stored(7), ItemKind::File);
        bad_gz_item.tags.push(
            TypedTag::new(
                SType::Itemfile,
                bad_gz_path.to_string_lossy().as_ref(),
            ),
            Origin::File,
        );
        bad_gz_item
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);

        let img_path = dir.join("pic.png");
        fs::write(&img_path, b"\x89PNG").unwrap();
        let img_item = file_item(8, &dir_str, "pic.png", false);

        let sub_dir = dir.join("sub");
        fs::create_dir(&sub_dir).unwrap();
        fs::write(sub_dir.join("inner.txt"), "x").unwrap();
        let dir_item = file_item(9, &dir_str, "sub", true);

        let stored_item = Item::new_empty(ItemId::Stored(10), ItemKind::Item);
        let volatile_item =
            Item::new_empty(ItemId::Volatile(11), ItemKind::Item);
        let tag_item = Item::new_empty(ItemId::Stored(12), ItemKind::Tag);
        let missing_item = file_item(13, &dir_str, "missing.txt", false);

        let cases = [
            ("txt", txt_item),
            ("ro", ro_item),
            ("big", big_item),
            ("bin_raw", bin_raw_item),
            ("bin_slot", bin_slot_item),
            ("gz", gz_item),
            ("bad_gz", bad_gz_item),
            ("img", img_item),
            ("dir", dir_item),
            ("stored_item", stored_item),
            ("volatile_item", volatile_item),
            ("tag_item", tag_item),
            ("missing", missing_item),
        ];
        for (label, item) in cases {
            let combined = load_preview_with_editability(&item);
            let expected = (load_preview(&item), item_editability(&item));
            assert_eq!(combined, expected, "mismatch for case {label}");
        }
        fs::set_permissions(&ro_path, fs::Permissions::from_mode(0o644))
            .unwrap();
    }
}

mod preview_ui_tests {
    use std::cell::Cell;
    use std::fs;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::prelude::*;
    use relm4::gtk::{gdk, glib};

    use super::super::preview::{
        FocusNav, FocusPreviewMode, PreviewContent, TEXT_FONT_SIZE_DEFAULT,
    };
    use super::super::widgets::{
        build_close_button, build_mode_switcher, build_nav_pos_label,
        build_preview_body, PreparedImageViewer,
    };
    use crate::app::Msg;
    use crate::test_support::TempHome;

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut out = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(node) = stack.pop() {
            out.push(node.clone());
            let mut child = node.first_child();
            while let Some(next) = child {
                stack.push(next.clone());
                child = next.next_sibling();
            }
        }
        out
    }

    #[test]
    fn preview_builders_support_two_slot_modes_close_and_viewer() {
        crate::on_gtk_thread(|| {
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let sink = seen.clone();
            relm4::gtk::glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    sink.borrow_mut().push(msg);
                }
            });
            let modes = build_mode_switcher(FocusPreviewMode::Medium, &tx);
            let mut names = Vec::new();
            let mut icons = Vec::new();
            let mut cur = modes.first_child();
            while let Some(child) = cur {
                if let Ok(b) = child.clone().downcast::<gtk::Button>() {
                    names.push(b.widget_name().to_string());
                    let icon = descendants(b.upcast_ref())
                        .into_iter()
                        .find_map(|w| w.downcast::<gtk::Image>().ok())
                        .and_then(|img| img.icon_name().map(|s| s.to_string()));
                    icons.push(icon);
                }
                cur = child.next_sibling();
            }
            assert_eq!(names, vec!["focus-mode-large"]);
            assert_eq!(
                icons,
                vec![Some("view-fullscreen-symbolic".to_string())]
            );

            let modes_large = build_mode_switcher(FocusPreviewMode::Large, &tx);
            let restore_btn = modes_large
                .first_child()
                .and_downcast::<gtk::Button>()
                .unwrap();
            assert_eq!(restore_btn.widget_name(), "focus-mode-medium");
            let restore_icon = descendants(restore_btn.upcast_ref())
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Image>().ok())
                .and_then(|img| img.icon_name().map(|s| s.to_string()));
            assert_eq!(restore_icon.as_deref(), Some("view-restore-symbolic"));

            let pos = build_nav_pos_label(FocusNav {
                index: 0,
                total: 2,
                has_more: true,
            });
            assert_eq!(pos.text(), "1 / 2+");

            let close = build_close_button(&tx);
            close.emit_clicked();
            let main = relm4::gtk::glib::MainContext::default();
            while main.iteration(false) {}
            assert!(seen
                .borrow()
                .iter()
                .any(|m| matches!(m, Msg::ClickBackground)));

            let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));
            let dir = TempHome::new("preview-widget-test");
            let bad_img = dir.join("broken.png");
            fs::write(&bad_img, b"not-a-png").unwrap();
            assert!(build_preview_body(
                &PreviewContent::Image {
                    path: bad_img.clone()
                },
                FocusPreviewMode::Medium,
                None,
                &font_size,
                &tx,
            )
            .is_none());
            assert!(PreparedImageViewer::prepare(&bad_img).is_none());

            let empty_dir = build_preview_body(
                &PreviewContent::Directory {
                    entries: Vec::new(),
                    truncated: false,
                },
                FocusPreviewMode::Medium,
                None,
                &font_size,
                &tx,
            )
            .expect("empty dir renders");
            let labels: Vec<String> = descendants(&empty_dir.body)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .map(|l| l.text().to_string())
                .collect();
            assert!(labels.iter().any(|t| t == "空のディレクトリ"));
        });
    }

    #[test]
    fn overlay_detaches_side_nav_hud_controllers() {
        crate::on_gtk_thread(|| {
            let dir = TempHome::new("preview-hud-detach");
            let img = dir.join("tiny.png");
            let tex = gdk::MemoryTexture::new(
                1,
                1,
                gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_static(&[0, 128, 255, 255]),
                4,
            );
            fs::write(&img, &tex.save_to_png_bytes()).unwrap();

            let nav_prev = gtk::Button::with_label("◀");
            let nav_next = gtk::Button::with_label("▶");
            let base_prev = nav_prev.observe_controllers().n_items();
            let base_next = nav_next.observe_controllers().n_items();

            let viewer = PreparedImageViewer::prepare(&img).expect("valid png");
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let overlay = viewer.build_overlay(
                &top,
                &actions,
                &[&nav_prev, &nav_next],
                None,
            );
            let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
            host.append(&overlay);
            assert_eq!(nav_prev.observe_controllers().n_items(), base_prev + 1);
            assert_eq!(nav_next.observe_controllers().n_items(), base_next + 1);

            host.remove(&overlay);
            assert_eq!(nav_prev.observe_controllers().n_items(), base_prev);
            assert_eq!(nav_next.observe_controllers().n_items(), base_next);
            assert!(!nav_prev.has_css_class("focus-hud-hidden"));
            assert!(nav_prev.can_target());
            assert!(!nav_next.has_css_class("focus-hud-hidden"));
            assert!(nav_next.can_target());

            let viewer2 =
                PreparedImageViewer::prepare(&img).expect("valid png");
            let top2 = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let actions2 = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let overlay2 = viewer2.build_overlay(
                &top2,
                &actions2,
                &[&nav_prev, &nav_next],
                None,
            );
            assert_eq!(nav_prev.observe_controllers().n_items(), base_prev + 1);
            assert_eq!(nav_next.observe_controllers().n_items(), base_next + 1);
            drop(overlay2);
            assert_eq!(nav_prev.observe_controllers().n_items(), base_prev);
            assert_eq!(nav_next.observe_controllers().n_items(), base_next);
        });
    }

    #[test]
    fn text_preview_applies_syntax_highlight_and_font_size_controls() {
        crate::on_gtk_thread(|| {
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
            let sink = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    sink.borrow_mut().push(msg);
                }
            });
            let dir = TempHome::new("preview-text-hl-font");
            let rs_path = dir.join("main.rs");
            let code = "fn main() {\n    // comment\n    let s = \"hi\";\n}";
            fs::write(&rs_path, code).unwrap();
            let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));
            let built = build_preview_body(
                &PreviewContent::Text {
                    text: code.to_string(),
                    source_path: Some(rs_path),
                    loaded_bytes: code.len(),
                    total_bytes: code.len(),
                    truncated: false,
                },
                FocusPreviewMode::Large,
                None,
                &font_size,
                &tx,
            )
            .expect("text preview");
            let tv = descendants(&built.body)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::TextView>().ok())
                .expect("text view");
            assert_eq!(tv.wrap_mode(), gtk::WrapMode::WordChar);
            let table = tv.buffer().tag_table();
            assert!(table.lookup("focus-text-font-size").is_some());
            assert!(
                crate::pump_until(std::time::Duration::from_secs(5), || {
                    table.size() > 1
                }),
                "expected highlight tags in tag table"
            );

            let bar = built.toolbar.expect("large toolbar");
            let by_name = |root: &gtk::Box, name: &str| {
                descendants(root.upcast_ref())
                    .into_iter()
                    .find_map(|w| {
                        (w.widget_name() == name)
                            .then(|| w.downcast::<gtk::Button>().ok())
                            .flatten()
                    })
                    .expect(name)
            };
            let inc = by_name(&bar, "focus-text-font-inc");
            let dec = by_name(&bar, "focus-text-font-dec");
            let reset = by_name(&bar, "focus-text-font-reset");
            assert_eq!(reset.label().as_deref(), Some("13px"));

            inc.emit_clicked();
            assert_eq!(font_size.get(), 14);
            assert_eq!(reset.label().as_deref(), Some("14px"));
            dec.emit_clicked();
            assert_eq!(font_size.get(), 13);
            inc.emit_clicked();
            reset.emit_clicked();
            assert_eq!(font_size.get(), TEXT_FONT_SIZE_DEFAULT);
            let main = glib::MainContext::default();
            while main.iteration(false) {}
            assert!(seen
                .borrow()
                .iter()
                .any(|m| matches!(m, Msg::SetFocusTextFontSize(14))));

            let note = build_preview_body(
                &PreviewContent::Text {
                    text: "plain memo".to_string(),
                    source_path: None,
                    loaded_bytes: 10,
                    total_bytes: 10,
                    truncated: false,
                },
                FocusPreviewMode::Medium,
                None,
                &font_size,
                &tx,
            )
            .expect("note preview");
            let note_tv = descendants(&note.body)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::TextView>().ok())
                .expect("note text view");
            assert_eq!(note_tv.buffer().tag_table().size(), 1);
            assert_eq!(note_tv.wrap_mode(), gtk::WrapMode::None);
            let note_bar = note.toolbar.expect("medium text toolbar");
            let _ = by_name(&note_bar, "focus-text-font-dec");
            let note_reset = by_name(&note_bar, "focus-text-font-reset");
            let note_inc = by_name(&note_bar, "focus-text-font-inc");
            note_inc.emit_clicked();
            assert_eq!(font_size.get(), TEXT_FONT_SIZE_DEFAULT + 1);
            assert_eq!(note_reset.label().as_deref(), Some("14px"));

            let huge = format!("{}{}", "a\n".repeat(7000), "z".repeat(5000));
            let huge_built = build_preview_body(
                &PreviewContent::Text {
                    text: huge.clone(),
                    source_path: None,
                    loaded_bytes: huge.len(),
                    total_bytes: huge.len(),
                    truncated: false,
                },
                FocusPreviewMode::Large,
                None,
                &font_size,
                &tx,
            )
            .expect("huge text preview");
            let huge_tv = descendants(&huge_built.body)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::TextView>().ok())
                .expect("huge text view");
            assert_eq!(huge_tv.wrap_mode(), gtk::WrapMode::None);
            let huge_bar = huge_built.toolbar.expect("huge toolbar");
            let wrap_btn = descendants(huge_bar.upcast_ref())
                .into_iter()
                .find_map(|w| {
                    (w.widget_name() == "focus-text-wrap")
                        .then(|| w.downcast::<gtk::ToggleButton>().ok())
                        .flatten()
                })
                .expect("wrap toggle");
            assert!(!wrap_btn.is_active());
            wrap_btn.set_active(true);
            assert_eq!(huge_tv.wrap_mode(), gtk::WrapMode::WordChar);
        });
    }

    #[test]
    fn large_image_canvas_cursor_name_matches_zoom_and_drag() {
        use super::super::widgets::{canvas_cursor_name, ImageZoom};

        assert_eq!(canvas_cursor_name(ImageZoom::AutoFit, false), None);
        assert_eq!(canvas_cursor_name(ImageZoom::AutoFit, true), None);
        assert_eq!(canvas_cursor_name(ImageZoom::FitFill, false), None);
        assert_eq!(canvas_cursor_name(ImageZoom::FitFill, true), None);
        assert_eq!(
            canvas_cursor_name(ImageZoom::Scale(1.0), false),
            Some("grab")
        );
        assert_eq!(
            canvas_cursor_name(ImageZoom::Scale(1.0), true),
            Some("grabbing")
        );
        assert_eq!(
            canvas_cursor_name(ImageZoom::Scale(2.0), false),
            Some("grab")
        );
    }

    #[test]
    fn large_image_viewer_updates_canvas_cursor_on_zoom() {
        crate::on_gtk_thread(|| {
            let dir = TempHome::new("preview-pan-cursor");
            let img = dir.join("tiny.png");
            let tex = gdk::MemoryTexture::new(
                1,
                1,
                gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_static(&[0, 128, 255, 255]),
                4,
            );
            fs::write(&img, &tex.save_to_png_bytes()).unwrap();

            let viewer = PreparedImageViewer::prepare(&img).expect("valid png");
            assert!(viewer.canvas.cursor().is_none());

            let by_name = |name: &str| -> gtk::Button {
                descendants(viewer.toolbar().upcast_ref())
                    .into_iter()
                    .find_map(|w| {
                        (w.widget_name() == name)
                            .then(|| w.downcast::<gtk::Button>().ok())
                            .flatten()
                    })
                    .expect(name)
            };
            by_name("focus-image-zoom-100").emit_clicked();
            let grab_name = viewer
                .canvas
                .cursor()
                .and_then(|c| c.name())
                .map(|s| s.to_string());
            assert_eq!(grab_name.as_deref(), Some("grab"));

            by_name("focus-image-zoom-fit").emit_clicked();
            assert!(viewer.canvas.cursor().is_none());
        });
    }

    #[test]
    fn text_editor_buffer_has_no_strong_reference_cycle() {
        use super::super::widgets::{build_text_editor_preview, TextEditInit};
        use crate::focus::drafts::{content_hash, DraftStore};
        use ttfm::types::ItemId;

        crate::on_gtk_thread(|| {
            let dir = TempHome::new("preview-editor-no-cycle");
            let (tx, _rx) = relm4::channel::<Msg>();
            let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));
            let dirty_dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let init = TextEditInit {
                item_id: ItemId::Stored(1),
                base_text: "hello".into(),
                base_hash: content_hash("hello"),
                fingerprint: None,
                generation: 1,
                restored_draft: None,
                draft_store: DraftStore::new(dir.to_path_buf()),
                dirty_dot,
            };
            let built = build_text_editor_preview(
                None,
                FocusPreviewMode::Medium,
                &font_size,
                &tx,
                init,
            );
            let weak_buf = built.editor.as_ref().unwrap().buffer.downgrade();
            drop(built);
            assert!(
            weak_buf.upgrade().is_none(),
            "ActiveTextEditor and TextBuffer must not form a reference cycle"
        );
        });
    }

    #[test]
    fn apply_syntax_highlight_matches_multibyte_offsets_and_reuses_tags() {
        use super::super::preview::highlight_source_text;
        use std::collections::HashSet;

        crate::on_gtk_thread(|| {
            let dir = TempHome::new("preview-text-hl-multibyte");
            let rs_path = dir.join("sample.rs");
            let code = "fn first() {\n\
            \x20   // 日本語コメント 🚀✨\n\
            \x20   let a = \"こんにちは🎉\";\n\
            \x20   let b = \"世界\";\n\
            }\n\
            fn second() {\n\
            \x20   // 二つ目のコメント\n\
            \x20   let c = a;\n\
            }\n";
            fs::write(&rs_path, code).unwrap();
            let (tx, _rx) = relm4::channel::<Msg>();
            let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));
            let built = build_preview_body(
                &PreviewContent::Text {
                    text: code.to_string(),
                    source_path: Some(rs_path.clone()),
                    loaded_bytes: code.len(),
                    total_bytes: code.len(),
                    truncated: false,
                },
                FocusPreviewMode::Large,
                None,
                &font_size,
                &tx,
            )
            .expect("text preview");
            let tv = descendants(&built.body)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::TextView>().ok())
                .expect("text view");
            let buffer = tv.buffer();
            assert!(
                crate::pump_until(std::time::Duration::from_secs(5), || {
                    buffer.tag_table().size() > 1
                }),
                "expected async highlight tags in tag table"
            );
            let spans = highlight_source_text(code, Some(&rs_path));
            assert!(
                spans.len() > 6,
                "expected multiple spans: {}",
                spans.len()
            );
            let distinct: HashSet<_> =
                spans.iter().map(|s| (s.fg, s.bold, s.italic)).collect();
            assert!(
                distinct.len() < spans.len(),
                "expected repeated highlight styles to reuse tags"
            );
            assert_eq!(
            buffer.tag_table().size() as usize,
            distinct.len() + 1,
            "tag table must have font-size tag plus one tag per unique style"
        );
            for span in &spans {
                let (r, g, b, a) = span.fg;
                let name = format!(
                    "hl-{r:02x}{g:02x}{b:02x}{a:02x}-{}-{}",
                    u8::from(span.bold),
                    u8::from(span.italic)
                );
                let tag =
                    buffer.tag_table().lookup(&name).expect("hl tag exists");
                let start = buffer.iter_at_offset(span.start_char as i32);
                assert!(
                    start.has_tag(&tag),
                    "missing tag {name} at char {} (total {})",
                    span.start_char,
                    code.chars().count()
                );
                let last = buffer.iter_at_offset((span.end_char - 1) as i32);
                assert!(
                    last.has_tag(&tag),
                    "missing tag {name} at end-1 char {}",
                    span.end_char - 1
                );
            }
        });
    }

    #[test]
    fn async_syntax_highlight_applies_in_background_and_ignores_stale_buffer() {
        use std::time::Duration;

        crate::on_gtk_thread(|| {
            let dir = TempHome::new("preview-text-hl-async-md");
            let md_path = dir.join("README.md");
            let md = "# Title\n\n- **bold** item\n- `code`\n";
            fs::write(&md_path, md).unwrap();
            let (tx, _rx) = relm4::channel::<Msg>();
            let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));

            // 1. Plain text and font-size tag appear immediately; hl-* arrives
            // asynchronously on the main loop.
            let built = build_preview_body(
                &PreviewContent::Text {
                    text: md.to_string(),
                    source_path: Some(md_path.clone()),
                    loaded_bytes: md.len(),
                    total_bytes: md.len(),
                    truncated: false,
                },
                FocusPreviewMode::Large,
                None,
                &font_size,
                &tx,
            )
            .expect("md preview");
            let tv = descendants(&built.body)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::TextView>().ok())
                .expect("text view");
            let buf = tv.buffer();
            let (s, e) = (buf.start_iter(), buf.end_iter());
            assert_eq!(buf.text(&s, &e, false).as_str(), md);
            assert!(buf.tag_table().lookup("focus-text-font-size").is_some());
            assert!(
                crate::pump_until(Duration::from_secs(5), || {
                    buf.tag_table().size() > 1
                }),
                "expected async markdown highlight tags"
            );

            // 2. Modifying the buffer before pumping discards stale hl-* tags.
            let stale = build_preview_body(
                &PreviewContent::Text {
                    text: md.to_string(),
                    source_path: Some(md_path),
                    loaded_bytes: md.len(),
                    total_bytes: md.len(),
                    truncated: false,
                },
                FocusPreviewMode::Large,
                None,
                &font_size,
                &tx,
            )
            .expect("stale md preview");
            let stale_tv = descendants(&stale.body)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::TextView>().ok())
                .expect("stale text view");
            let stale_buf = stale_tv.buffer();
            stale_buf.set_text("changed before highlight finished");
            assert!(
                !crate::pump_until(Duration::from_millis(200), || {
                    stale_buf.tag_table().size() > 1
                }),
                "stale async highlight must not tag modified buffer"
            );
        });
    }
}

mod focus_model_tests {
    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};

    use super::super::model::{
        copy_text_for_selection, focus_actions_for, format_tags_for_clipboard,
        tags_definition_query, types_definition_query, virtual_tag_item,
        virtual_type_item, FocusAction,
    };
    use crate::domain::tags::{
        format_tag_display, format_tag_label, parse_tag, tag_definition_query,
        type_definition_query,
    };

    #[test]
    fn focus_actions_resolve_query_actions_only_for_tag_type_and_dir() {
        let mut stored_tag =
            virtual_tag_item(&parse_tag("project:selector").unwrap());
        stored_tag.id = ItemId::Stored(10);
        assert_eq!(
            focus_actions_for(&[stored_tag]),
            vec![
                FocusAction::QueryReplace("project:selector".into()),
                FocusAction::QueryAppend("project:selector".into()),
                FocusAction::ShowAsItem("tag:\"project:selector\"".into()),
                FocusAction::Delete,
            ]
        );

        let spaced_tag = virtual_tag_item(&parse_tag("note:\"a b\"").unwrap());
        assert_eq!(
            focus_actions_for(&[spaced_tag]),
            vec![
                FocusAction::RegisterDef(
                    crate::domain::tags::VolatileDefTarget::Tag(
                        parse_tag("note:\"a b\"").unwrap()
                    )
                ),
                FocusAction::QueryReplace("note:\"a b\"".into()),
                FocusAction::QueryAppend("note:\"a b\"".into()),
                FocusAction::ShowAsItem("tag:\"note:a b\"".into()),
            ]
        );

        let type_item = virtual_type_item(&TagType::from("project"));
        let type_status = virtual_type_item(&TagType::from("status"));
        assert_eq!(
            focus_actions_for(std::slice::from_ref(&type_item)),
            vec![
                FocusAction::RegisterDef(
                    crate::domain::tags::VolatileDefTarget::Type(
                        TagType::from("project")
                    )
                ),
                FocusAction::QueryReplace("project:*".into()),
                FocusAction::QueryAppend("project:*".into()),
                FocusAction::ShowAsItem("type:project".into()),
            ]
        );
        assert_eq!(
            focus_actions_for(&[type_item, type_status]),
            vec![
                FocusAction::QueryReplace("project:* | status:*".into()),
                FocusAction::QueryAppend("project:* | status:*".into()),
                FocusAction::ShowAsItem("type:project | type:status".into()),
            ]
        );

        let mut dir = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        dir.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        dir.tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
        dir.tags
            .push(TypedTag::new(SType::Filename, "docs"), Origin::File);
        dir.tags
            .push(TypedTag::new(SType::Name, "docs"), Origin::Builtin);
        assert_eq!(
            focus_actions_for(&[dir]),
            vec![
                FocusAction::QueryReplace("parentdir:\"/tmp/docs\"".into()),
                FocusAction::QueryAppend("parentdir:\"/tmp/docs\"".into()),
                FocusAction::Delete,
            ]
        );

        let mut file = Item::new_empty(ItemId::Stored(3), ItemKind::File);
        file.tags
            .push(TypedTag::new(SType::Name, "main.rs"), Origin::Builtin);
        assert_eq!(
            focus_actions_for(std::slice::from_ref(&file)),
            vec![FocusAction::OpenExternal, FocusAction::Delete]
        );

        let other = Item::new_empty(ItemId::Stored(4), ItemKind::File);
        assert_eq!(
            focus_actions_for(&[file, other]),
            vec![
                FocusAction::QueryReplace(
                    "item_id:User(3) | item_id:User(4)".into()
                ),
                FocusAction::OpenExternal,
                FocusAction::Delete,
            ]
        );

        let t1 = virtual_tag_item(&parse_tag("project:selector").unwrap());
        let t2 = virtual_tag_item(&parse_tag("status:todo").unwrap());
        assert_eq!(
            focus_actions_for(&[t1, t2]),
            vec![
                FocusAction::QueryReplace(
                    "project:selector | status:todo".into(),
                ),
                FocusAction::QueryAppend(
                    "project:selector | status:todo".into(),
                ),
                FocusAction::ShowAsItem(
                    "tag:\"project:selector\" | tag:\"status:todo\"".into(),
                ),
            ]
        );
    }

    #[test]
    fn definition_query_formats_tags_and_types_with_escaping() {
        let t1 = parse_tag("project:selector").unwrap();
        let t2 = parse_tag("note:\"a b\"").unwrap();
        assert_eq!(tag_definition_query(&t1), "tag:\"project:selector\"");
        assert_eq!(tags_definition_query(&[]), None);
        assert_eq!(
            tags_definition_query(&[t1, t2]),
            Some("tag:\"project:selector\" | tag:\"note:a b\"".into())
        );

        let k1 = TagType::from("project");
        let k2 = TagType::from("two words");
        assert_eq!(type_definition_query(&k1), "type:project");
        assert_eq!(type_definition_query(&k2), "type:\"two words\"");
        assert_eq!(types_definition_query(&[]), None);
        assert_eq!(
            types_definition_query(&[k1, TagType::from("status")]),
            Some("type:project | type:status".into())
        );
    }

    #[test]
    fn item_title_skips_empty_name_and_uses_definition() {
        let mut item = Item::new_empty(ItemId::Stored(9), ItemKind::Tag);
        item.tags
            .push(TypedTag::new(SType::Name, ""), Origin::Builtin);
        item.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::Builtin,
        );
        assert_eq!(crate::domain::tags::item_title(&item), "project:beta");

        let mut null_tag = Item::new_empty(ItemId::Stored(10), ItemKind::Tag);
        null_tag
            .tags
            .push(TypedTag::new(SType::Name, "NULL"), Origin::User);
        null_tag.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::User,
        );
        assert_eq!(crate::domain::tags::item_title(&null_tag), "project:beta");

        let mut null_type = Item::new_empty(ItemId::Stored(11), ItemKind::Type);
        null_type
            .tags
            .push(TypedTag::new(SType::Name, "NULL"), Origin::User);
        null_type
            .tags
            .push(TypedTag::new(SType::Definition, "mood"), Origin::User);
        assert_eq!(crate::domain::tags::item_title(&null_type), "mood");
    }

    #[test]
    fn clipboard_copy_formats_selected_tags_as_type_colon_label() {
        let t1 = parse_tag("status:todo").unwrap();
        let t2 = parse_tag("note:\"a b\"").unwrap();
        assert_eq!(format_tags_for_clipboard(&[]), None);
        assert_eq!(
            format_tags_for_clipboard(&[t1.clone(), t2.clone()]),
            Some("status:todo\nnote:a b".to_string())
        );

        let tag_item = virtual_tag_item(&t1);
        let file_item = Item::new_empty(ItemId::Stored(5), ItemKind::File);
        assert_eq!(
            copy_text_for_selection(
                &[t2],
                std::slice::from_ref(&tag_item),
                std::slice::from_ref(&file_item),
            ),
            Some("note:a b".to_string())
        );
        assert_eq!(
            copy_text_for_selection(&[], &[tag_item.clone()], &[]),
            Some("status:todo".to_string())
        );
        assert_eq!(
            copy_text_for_selection(&[], &[], &[tag_item]),
            Some("status:todo".into())
        );
        assert_eq!(copy_text_for_selection(&[], &[], &[file_item]), None);
    }

    #[test]
    fn format_tag_display_uses_registry_format_display() {
        let kb = TypedTag::new(SType::Size, 1500_i64);
        assert_eq!(format_tag_label(&kb), "1.50KB");
        assert_eq!(format_tag_display(&kb), "size:1.50KB");

        let bytes = TypedTag::new(SType::Size, 42_i64);
        assert_eq!(format_tag_display(&bytes), "size:42B");

        let mtime = TypedTag::new(SType::Mtime, 1_700_000_000_i64);
        let mtime_lbl = format_tag_label(&mtime);
        assert_ne!(mtime_lbl, "1700000000");
        assert_eq!(mtime_lbl.len(), 16);
        assert!(mtime_lbl.contains('-'));
        assert!(mtime_lbl.contains(':'));
        assert_eq!(format_tag_display(&mtime), format!("mtime:{mtime_lbl}"));

        let plain = parse_tag("status:todo").unwrap();
        assert_eq!(format_tag_label(&plain), "todo");
        assert_eq!(format_tag_display(&plain), "status:todo");

        let item_id = parse_tag("item_id:2305843009213693952").unwrap();
        assert_eq!(format_tag_label(&item_id), "File(0)");
        assert_eq!(format_tag_display(&item_id), "item_id:File(0)");
    }

    #[test]
    fn tag_text_and_id_query_use_local_origin_form_without_quotes() {
        use crate::domain::tags::{id_query, parse_tag, tag_text};

        for (origin, offset, expected) in [
            (Origin::File, 1_i64, "File(1)"),
            (Origin::User, 2_i64, "User(2)"),
            (Origin::Builtin, 3_i64, "Sys(3)"),
            (Origin::Plugin, 4_i64, "Plg(4)"),
        ] {
            let raw = origin.block_lo() + offset;
            let tag = TypedTag::new(SType::ItemId, raw);
            let txt = tag_text(&tag);
            assert_eq!(txt, format!("item_id:{expected}"));
            assert_eq!(parse_tag(&txt).unwrap().as_str(), expected);
            assert_eq!(
                id_query(&[ItemId::Stored(raw)]),
                format!("item_id:{expected}")
            );
        }

        let link = TypedTag::new(SType::Filelink, Origin::File.block_lo() + 9);
        let link_txt = tag_text(&link);
        assert_eq!(link_txt, "filelink:File(9)");
        assert_eq!(parse_tag(&link_txt).unwrap().as_str(), "File(9)");
    }

    #[test]
    fn type_properties_resolve_builtin_user_and_badges() {
        use ttfm::edit::EditStrategy;
        use ttfm::tag::TagRegistry;
        use ttfm::types::BiticalType;

        use super::super::model::{
            data_type_label, resolve_type_properties, strategy_label,
            type_property_badges, TypeProperties,
        };

        let registry = TagRegistry::with_standard();
        let size_props =
            resolve_type_properties(&registry, &TagType::from("size"));
        assert_eq!(
            size_props,
            TypeProperties {
                is_builtin: true,
                strategy: None,
                data_type: Some(BiticalType::Integer),
            }
        );
        assert_eq!(
            type_property_badges(&size_props),
            vec!["戦略: 編集不可", "区分: 組み込み", "型: integer"]
        );

        let filename_props =
            resolve_type_properties(&registry, &TagType::from("filename"));
        assert_eq!(
            filename_props,
            TypeProperties {
                is_builtin: true,
                strategy: Some(EditStrategy::Relocate),
                data_type: Some(BiticalType::String),
            }
        );
        assert_eq!(
            type_property_badges(&filename_props),
            vec!["戦略: Relocate", "区分: 組み込み", "型: string"]
        );

        let default_user =
            resolve_type_properties(&registry, &TagType::from("project"));
        assert_eq!(
            default_user,
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Append),
                data_type: None,
            }
        );
        assert_eq!(
            type_property_badges(&default_user),
            vec!["戦略: Append", "区分: ユーザー定義"]
        );

        let configured = TypeProperties {
            is_builtin: false,
            strategy: Some(EditStrategy::Replace),
            data_type: Some(BiticalType::String),
        };
        assert_eq!(
            type_property_badges(&configured),
            vec!["戦略: Replace", "区分: ユーザー定義", "型: string"]
        );

        assert_eq!(strategy_label(Some(EditStrategy::RemoveOnly)), "削除のみ");
        assert_eq!(strategy_label(Some(EditStrategy::SetFileAttr)), "属性更新");
        assert_eq!(
            strategy_label(Some(EditStrategy::ModifyInjection)),
            "自動注入"
        );
        assert_eq!(data_type_label(BiticalType::Double), "double");
        assert_eq!(data_type_label(BiticalType::Boolean), "boolean");
        assert_eq!(data_type_label(BiticalType::Uuid), "uuid");
    }

    #[test]
    fn focus_type_for_definition_matches_only_type_and_tag() {
        use super::super::model::focus_type_for_definition;

        let type_item = virtual_type_item(&TagType::from("project"));
        assert_eq!(
            focus_type_for_definition(&type_item),
            Some(TagType::from("project"))
        );

        let tag_item = virtual_tag_item(&parse_tag("status:todo").unwrap());
        assert_eq!(
            focus_type_for_definition(&tag_item),
            Some(TagType::from("status"))
        );

        let file = Item::new_empty(ItemId::Stored(1), ItemKind::File);
        let item = Item::new_empty(ItemId::Stored(2), ItemKind::Item);
        let volatile = Item::new_empty(ItemId::Volatile(0), ItemKind::Volatile);
        assert_eq!(focus_type_for_definition(&file), None);
        assert_eq!(focus_type_for_definition(&item), None);
        assert_eq!(focus_type_for_definition(&volatile), None);
    }

    #[test]
    fn meta_wildcard_tags_skip_definition_actions() {
        use super::super::model::focus_type_for_definition;
        use crate::domain::tags::{
            is_editable, is_meta_wildcard_item, is_meta_wildcard_tag,
            meta_wildcard_hint, meta_wildcard_tags,
        };

        let [tag_all, type_all] = meta_wildcard_tags();
        assert!(is_meta_wildcard_tag(&tag_all));
        assert!(is_meta_wildcard_tag(&type_all));
        assert!(!is_editable(&tag_all.tag_type()));
        assert!(!is_editable(&type_all.tag_type()));
        assert!(!is_meta_wildcard_tag(&parse_tag("status:todo").unwrap()));

        let tag_item = virtual_tag_item(&tag_all);
        let type_item = virtual_tag_item(&type_all);
        assert!(is_meta_wildcard_item(&tag_item));
        assert!(is_meta_wildcard_item(&type_item));
        assert_eq!(crate::domain::tags::item_title(&tag_item), "tag:*");
        assert_eq!(crate::domain::tags::item_title(&type_item), "type:*");
        assert!(meta_wildcard_hint(&tag_item).is_some());
        assert!(meta_wildcard_hint(&type_item).is_some());
        assert_eq!(focus_type_for_definition(&tag_item), None);
        assert_eq!(focus_type_for_definition(&type_item), None);

        assert_eq!(
            focus_actions_for(&[tag_item.clone()]),
            vec![
                FocusAction::QueryReplace("tag:*".into()),
                FocusAction::QueryAppend("tag:*".into()),
            ]
        );
        assert_eq!(
            focus_actions_for(&[type_item]),
            vec![
                FocusAction::QueryReplace("type:*".into()),
                FocusAction::QueryAppend("type:*".into()),
            ]
        );

        let todo = parse_tag("status:todo").unwrap();
        let todo_item = virtual_tag_item(&todo);
        assert_eq!(
            tags_definition_query(&[tag_all, todo]),
            Some("tag:\"status:todo\"".into())
        );
        assert_eq!(
            focus_actions_for(&[tag_item, todo_item]),
            vec![
                FocusAction::QueryReplace("tag:* | status:todo".into()),
                FocusAction::QueryAppend("tag:* | status:todo".into()),
                FocusAction::ShowAsItem("tag:\"status:todo\"".into()),
            ]
        );
    }

    #[test]
    fn item_path_prefers_itemfile_when_present() {
        use std::path::PathBuf;

        let mut item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        item.tags.push(
            TypedTag::new(
                SType::Itemfile,
                "/home/user/.ttfm/itemfile/10/a.png",
            ),
            Origin::File,
        );
        item.tags
            .push(TypedTag::new(SType::Name, "a.png"), Origin::File);
        assert_eq!(
            crate::domain::tags::item_path(&item),
            Some(PathBuf::from("/home/user/.ttfm/itemfile/10/a.png"))
        );
    }

    #[test]
    fn itemfile_type_properties_resolve_string_remove_only() {
        use ttfm::edit::EditStrategy;
        use ttfm::tag::TagRegistry;
        use ttfm::types::BiticalType;

        let registry = TagRegistry::with_standard();
        let props = crate::domain::tags::resolve_type_properties(
            &registry,
            &TagType::Base(SType::Itemfile),
        );
        assert!(props.is_builtin);
        assert_eq!(props.strategy, Some(EditStrategy::RemoveOnly));
        assert_eq!(props.data_type, Some(BiticalType::String));
    }

    #[test]
    fn replace_tag_helpers_validate_strategies_and_queries() {
        use crate::domain::tags::{
            build_replace_new_tag, build_replace_old_query,
            can_change_tag_type, can_replace_tag,
        };

        assert!(can_replace_tag(&TagType::from("project")));
        assert!(can_replace_tag(&TagType::Base(SType::Name)));
        assert!(can_replace_tag(&TagType::Base(SType::Rank)));
        assert!(can_replace_tag(&TagType::Base(SType::Path)));
        assert!(can_replace_tag(&TagType::Base(SType::Mtime)));
        assert!(!can_replace_tag(&TagType::Base(SType::ItemId)));
        assert!(!can_replace_tag(&TagType::Base(SType::Itemfile)));
        assert!(!can_replace_tag(&TagType::Base(SType::Size)));

        assert!(can_change_tag_type(&TagType::from("project")));
        assert!(can_change_tag_type(&TagType::Base(SType::Path)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Name)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Rank)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Mtime)));
        assert!(!can_change_tag_type(&TagType::Base(SType::Filename)));

        let old = parse_tag("status:todo").unwrap();
        assert_eq!(build_replace_old_query(&old, None), "status:todo");
        assert_eq!(
            build_replace_old_query(
                &old,
                Some(&[ItemId::Stored(1), ItemId::Stored(2)])
            ),
            "(item_id:User(1) | item_id:User(2)) & status:todo"
        );

        assert_eq!(
            build_replace_new_tag("project", "done").unwrap(),
            parse_tag("project:done").unwrap()
        );
        assert_eq!(
            build_replace_new_tag("name", "two words").unwrap(),
            TypedTag::new(SType::Name, "two words")
        );
        assert!(build_replace_new_tag("", "done").is_err());
        assert!(build_replace_new_tag("project", "").is_err());
        assert!(build_replace_new_tag("project", "a*").is_err());
        assert!(build_replace_new_tag("size", "10").is_err());
        assert!(build_replace_new_tag("item_id", "1").is_err());
    }

    #[test]
    fn item_path_uses_itemfile_path_or_filename_never_name() {
        use std::path::PathBuf;

        let mut housed = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        housed.tags.push(
            TypedTag::new(
                SType::Itemfile,
                "/home/user/.ttfm/itemfile/10/a.png",
            ),
            Origin::File,
        );
        housed
            .tags
            .push(TypedTag::new(SType::Path, "/a/b/real.png"), Origin::File);
        housed
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(
            crate::domain::tags::item_path(&housed),
            Some(PathBuf::from("/home/user/.ttfm/itemfile/10/a.png"))
        );

        let mut with_path = Item::new_empty(ItemId::Stored(11), ItemKind::File);
        with_path
            .tags
            .push(TypedTag::new(SType::Path, "/a/b/real.png"), Origin::File);
        with_path
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(
            crate::domain::tags::item_path(&with_path),
            Some(PathBuf::from("/a/b/real.png"))
        );

        let mut with_filename =
            Item::new_empty(ItemId::Stored(12), ItemKind::File);
        with_filename
            .tags
            .push(TypedTag::new(SType::Parentdir, "/a/b"), Origin::File);
        with_filename
            .tags
            .push(TypedTag::new(SType::Filename, "real.png"), Origin::File);
        with_filename
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(
            crate::domain::tags::item_path(&with_filename),
            Some(PathBuf::from("/a/b/real.png"))
        );

        let mut name_only = Item::new_empty(ItemId::Stored(13), ItemKind::File);
        name_only
            .tags
            .push(TypedTag::new(SType::Parentdir, "/a/b"), Origin::File);
        name_only
            .tags
            .push(TypedTag::new(SType::Name, "alias"), Origin::User);
        assert_eq!(crate::domain::tags::item_path(&name_only), None);
    }

    #[test]
    fn definition_key_separates_definition_from_display_name() {
        let mut custom_tag = Item::new_empty(ItemId::Stored(20), ItemKind::Tag);
        custom_tag.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::User,
        );
        custom_tag
            .tags
            .push(TypedTag::new(SType::Name, "My Beta"), Origin::User);
        assert_eq!(
            crate::domain::tags::definition_key(&custom_tag),
            "project:beta"
        );
        assert_eq!(crate::domain::tags::item_title(&custom_tag), "My Beta");
        assert_eq!(
            super::super::model::focus_type_for_definition(&custom_tag),
            Some(TagType::from("project"))
        );
        assert_eq!(
            super::super::model::focus_query_operand(&custom_tag).as_deref(),
            Some("project:beta")
        );

        let mut null_tag = Item::new_empty(ItemId::Stored(21), ItemKind::Tag);
        null_tag.tags.push(
            TypedTag::new(SType::Definition, "project:beta"),
            Origin::User,
        );
        null_tag
            .tags
            .push(TypedTag::new(SType::Name, "NULL"), Origin::User);
        assert_eq!(
            crate::domain::tags::definition_key(&null_tag),
            "project:beta"
        );
        assert_eq!(crate::domain::tags::item_title(&null_tag), "project:beta");
    }

    #[test]
    fn item_kind_and_new_builtin_type_properties_match_ttfm_0_2_4() {
        use ttfm::edit::EditStrategy;
        use ttfm::tag::TagRegistry;
        use ttfm::types::BiticalType;

        let item = Item::new_empty(ItemId::Stored(40), ItemKind::Item);
        assert!(!crate::domain::tags::item_title(&item).starts_with("[ITEM] "));
        assert!(!crate::domain::tags::can_untag(&TagType::Base(
            SType::ItemfileType
        )));
        assert!(!crate::domain::tags::can_change_tag_type(&TagType::Base(
            SType::Itemdata
        )));
        assert!(!crate::domain::tags::can_change_tag_type(&TagType::Base(
            SType::ItemfileType
        )));

        let reg = TagRegistry::with_standard();
        for (stype, strategy, data_type) in [
            (
                SType::Definition,
                EditStrategy::ModifyInjection,
                BiticalType::String,
            ),
            (
                SType::ItemfileType,
                EditStrategy::Replace,
                BiticalType::String,
            ),
            (SType::Itemdata, EditStrategy::Replace, BiticalType::String),
            (SType::Filelink, EditStrategy::Append, BiticalType::Integer),
        ] {
            let props = crate::domain::tags::resolve_type_properties(
                &reg,
                &TagType::Base(stype),
            );
            assert!(props.is_builtin, "{stype:?}");
            assert_eq!(props.strategy, Some(strategy), "{stype:?}");
            assert_eq!(props.data_type, Some(data_type), "{stype:?}");
        }
    }

    #[test]
    fn item_all_tags_includes_representative_name_without_non_name_repr() {
        let mut file = Item::new_empty(ItemId::Stored(30), ItemKind::File);
        file.representative =
            vec![TypedTag::new(SType::Name, "main.rs")].into();
        let file_tags = crate::domain::tags::item_all_tags(&file);
        assert!(file_tags.contains(&TypedTag::new(SType::Name, "main.rs")));

        let mut ty = Item::new_empty(ItemId::Stored(31), ItemKind::Type);
        ty.representative = vec![TypedTag::new(SType::Type, "project")].into();
        let ty_tags = crate::domain::tags::item_all_tags(&ty);
        assert!(!ty_tags.contains(&TypedTag::new(SType::Type, "project")));
    }

    #[test]
    fn item_id_card_helpers_format_icons_classes_copy_and_tooltip() {
        use super::super::model::{
            card_id_icon, format_item_id_copy_text, format_item_id_tooltip,
            origin_id_num_css_class, stored_origin_offset, CardIdIcon,
            FOCUS_ID_TOOLTIP_MAX,
        };

        let mk = |origin: Origin, off: i64, kind: ItemKind| {
            Item::new_empty(ItemId::Stored(origin.block_lo() + off), kind)
        };
        assert_eq!(
            stored_origin_offset(ItemId::Stored(Origin::User.block_lo() + 4)),
            Some((Origin::User, 4))
        );
        assert_eq!(stored_origin_offset(ItemId::Volatile(1)), None);

        let mut dir = mk(Origin::File, 1, ItemKind::File);
        dir.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        let file = mk(Origin::File, 2, ItemKind::File);
        let user = mk(Origin::User, 3, ItemKind::Item);
        let plugin = mk(Origin::Plugin, 4, ItemKind::Item);
        let sys = mk(Origin::Builtin, 5, ItemKind::Item);
        let tag = mk(Origin::User, 6, ItemKind::Tag);
        let ty = mk(Origin::User, 7, ItemKind::Type);
        let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
        let mut vol_search_tag =
            Item::new_empty(ItemId::Volatile(1), ItemKind::Volatile);
        vol_search_tag
            .tags
            .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
        let mut vol_search_type =
            Item::new_empty(ItemId::Volatile(2), ItemKind::Volatile);
        vol_search_type
            .tags
            .push(TypedTag::new(SType::Type, "type"), Origin::Builtin);
        let vol_plain =
            Item::new_empty(ItemId::Volatile(3), ItemKind::Volatile);

        assert_eq!(
            card_id_icon(&dir, Some(Origin::File)),
            CardIdIcon::Theme("folder-symbolic")
        );
        assert_eq!(
            card_id_icon(&tag, Some(Origin::User)),
            CardIdIcon::Resource("typedtag-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&ty, Some(Origin::User)),
            CardIdIcon::Resource("typedtag-type-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol, None),
            CardIdIcon::Resource("typedtag-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol_search_tag, None),
            CardIdIcon::Resource("typedtag-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol_search_type, None),
            CardIdIcon::Resource("typedtag-type-symbolic.svg")
        );
        assert_eq!(
            card_id_icon(&vol_plain, None),
            CardIdIcon::Theme("text-x-generic-symbolic")
        );
        assert_eq!(
            card_id_icon(&file, Some(Origin::File)),
            CardIdIcon::Theme("text-x-generic-symbolic")
        );
        assert_eq!(
            card_id_icon(&user, Some(Origin::User)),
            CardIdIcon::Theme("avatar-default-symbolic")
        );
        assert_eq!(
            card_id_icon(&plugin, Some(Origin::Plugin)),
            CardIdIcon::Theme("application-x-addon-symbolic")
        );
        assert_eq!(
            card_id_icon(&sys, Some(Origin::Builtin)),
            CardIdIcon::Theme("emblem-system-symbolic")
        );

        assert_eq!(origin_id_num_css_class(Origin::File), None);
        assert_eq!(
            origin_id_num_css_class(Origin::User),
            Some("origin-id-num-user")
        );
        assert_eq!(
            origin_id_num_css_class(Origin::Plugin),
            Some("origin-id-num-plugin")
        );
        assert_eq!(
            origin_id_num_css_class(Origin::Builtin),
            Some("origin-id-num-builtin")
        );

        assert_eq!(format_item_id_copy_text(&[]), None);
        assert_eq!(format_item_id_copy_text(&[vol.clone()]), None);
        assert_eq!(
            format_item_id_copy_text(&[file.clone()]).as_deref(),
            Some("item_id:File(2)")
        );
        assert_eq!(
            format_item_id_copy_text(&[
                file.clone(),
                vol.clone(),
                user.clone()
            ])
            .as_deref(),
            Some("item_id:File(2)\nitem_id:User(3)")
        );

        assert_eq!(format_item_id_tooltip(&[]), None);
        assert_eq!(
            format_item_id_tooltip(&[vol.clone()]).as_deref(),
            Some("未登録（ID なし）")
        );
        assert_eq!(
            format_item_id_tooltip(&[vol.clone(), vol_plain]).as_deref(),
            Some("2 件（未登録・ID なし）")
        );
        assert_eq!(
            format_item_id_tooltip(&[file.clone(), vol]).as_deref(),
            Some("File(2)")
        );
        assert_eq!(
            format_item_id_tooltip(&[file.clone()]).as_deref(),
            Some("File(2)")
        );
        let two = format_item_id_tooltip(&[file, user]).unwrap();
        assert_eq!(two, "2 件\nFile(2)\nUser(3)");

        let many: Vec<Item> = (0..(FOCUS_ID_TOOLTIP_MAX + 5))
            .map(|i| mk(Origin::File, i as i64, ItemKind::File))
            .collect();
        let tip = format_item_id_tooltip(&many).unwrap();
        assert!(tip.starts_with("25 件\nFile(0)\n"), "{tip}");
        assert!(tip.contains("File(19)"), "{tip}");
        assert!(!tip.contains("File(20)"), "{tip}");
        assert!(tip.ends_with("\n... 他 5 件"), "{tip}");
    }

    #[test]
    fn icon_name_uses_ttfm_item_symbolic_for_item_kind() {
        let item = Item::new_empty(ItemId::Stored(1), ItemKind::Item);
        let file = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Volatile);
        assert_eq!(crate::domain::tags::icon_name(&item), "ttfm-item-symbolic");
        assert_eq!(
            crate::domain::tags::icon_name(&file),
            "text-x-generic-symbolic"
        );
        assert_eq!(
            crate::domain::tags::icon_name(&vol),
            "text-x-generic-symbolic"
        );
    }

    #[test]
    fn focus_card_responsive_sizes_scale_floor_and_shrink_to_frame() {
        use super::super::model::{
            focus_compact_card_width, focus_medium_card_size,
        };

        assert_eq!(focus_medium_card_size(1400, 900), (756, 648));
        assert_eq!(focus_medium_card_size(1100, 740), (594, 533));
        assert_eq!(focus_medium_card_size(820, 600), (500, 440));
        assert_eq!(focus_medium_card_size(700, 550), (500, 440));
        assert_eq!(focus_medium_card_size(500, 400), (468, 368));
        assert_eq!(focus_medium_card_size(0, 0), (500, 440));
        assert_eq!(focus_medium_card_size(1200, 400), (648, 368));

        assert_eq!(focus_compact_card_width(1400, 200), 400);
        assert_eq!(focus_compact_card_width(1400, 620), 620);
        assert_eq!(focus_compact_card_width(360, 200), 328);
        assert_eq!(focus_compact_card_width(360, 620), 328);
    }

    #[test]
    fn focus_top_bar_visibility_and_actions_avail_width() {
        use super::super::model::{
            focus_actions_avail_width, focus_top_bar_visibility,
        };

        assert_eq!(focus_top_bar_visibility(560), (true, true));
        assert_eq!(focus_top_bar_visibility(440), (true, true));
        assert_eq!(focus_top_bar_visibility(439), (false, true));
        assert_eq!(focus_top_bar_visibility(320), (false, true));
        assert_eq!(focus_top_bar_visibility(319), (false, false));

        assert_eq!(focus_actions_avail_width(560, 36), 524);
        assert_eq!(focus_actions_avail_width(200, 36), 164);
        assert_eq!(focus_actions_avail_width(120, 48), 120);
        assert_eq!(focus_actions_avail_width(0, 48), 120);
    }

    #[test]
    fn item_title_prefers_user_name_over_file_or_builtin_name() {
        let mut file = Item::new_empty(ItemId::Stored(5), ItemKind::File);
        file.tags
            .push(TypedTag::new(SType::Name, "disk.md"), Origin::File);
        assert_eq!(crate::domain::tags::item_title(&file), "disk.md");
        file.tags
            .push(TypedTag::new(SType::Name, "Display Title"), Origin::User);
        assert_eq!(crate::domain::tags::item_title(&file), "Display Title");
    }
}

#[cfg(test)]
#[test]
fn sample_file_bytes_produce_valid_png_jpg_and_multiline_text() {
    let png = crate::domain::db::sample_file_bytes("photos/cat.png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let jpg = crate::domain::db::sample_file_bytes("photos/sea.jpg");
    assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(jpg.ends_with(&[0xFF, 0xD9]));

    let readme = crate::domain::db::sample_file_bytes("selector/README.md");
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

        let png_tex = gdk::Texture::from_file(&gio::File::for_path(&png_path))
            .expect("sample PNG must decode");
        assert_eq!((png_tex.width(), png_tex.height()), (128, 96));

        let jpg_tex = gdk::Texture::from_file(&gio::File::for_path(&jpg_path))
            .expect("sample JPEG must decode");
        assert_eq!((jpg_tex.width(), jpg_tex.height()), (128, 96));

        let pano_path = dir.join("panorama.jpg");
        let tower_path = dir.join("tower.jpg");
        std::fs::write(
            &pano_path,
            crate::domain::db::sample_file_bytes("photos/panorama.jpg"),
        )
        .unwrap();
        std::fs::write(
            &tower_path,
            crate::domain::db::sample_file_bytes("photos/tower.jpg"),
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

#[test]
fn focus_action_arrows_use_unified_arrow_svg_in_bar_and_overflow() {
    crate::on_gtk_thread(|| {
        use relm4::gtk::{self, gio, prelude::*};
        use ttfm::types::ItemId;

        use crate::app::Msg;
        use crate::domain::tags::parse_tag;
        use crate::focus::model::virtual_tag_item;
        use crate::focus::preview::Editability;
        use crate::focus::FocusOverlay;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let focus = FocusOverlay::new(
            &overlay,
            &shell,
            crate::domain::db::Db::shared_samples(),
        );
        let mut tag_item =
            virtual_tag_item(&parse_tag("project:selector").unwrap());
        tag_item.id = ItemId::Stored(101);
        let find_button_image = |root: &gtk::Widget, target: &str| {
            crate::widget_descendants(root)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Button>().ok())
                .find(|btn| {
                    crate::widget_descendants(btn.upcast_ref())
                        .into_iter()
                        .filter_map(|w| w.downcast::<gtk::Label>().ok())
                        .any(|lbl| lbl.text() == target)
                })
                .and_then(|btn| {
                    crate::widget_descendants(btn.upcast_ref())
                        .into_iter()
                        .find_map(|w| w.downcast::<gtk::Image>().ok())
                })
        };
        let assert_arrow =
            |img: &gtk::Image, name: &str, rotate_cls: Option<&str>| {
                assert_eq!(img.widget_name(), name);
                assert_eq!(
                    img.has_css_class("icon-rotate-down"),
                    rotate_cls == Some("icon-rotate-down")
                );
                assert!(!img.has_css_class("icon-rotate-replace"));
                let base = img
                    .gicon()
                    .and_downcast::<gio::FileIcon>()
                    .and_then(|f| f.file().basename())
                    .and_then(|p| p.to_str().map(str::to_owned));
                assert_eq!(base.as_deref(), Some("arrow-symbolic.svg"));
            };

        let bar = focus.build_actions_row(
            std::slice::from_ref(&tag_item),
            Some(false),
            false,
            false,
            &Editability::NotApplicable,
            800,
        );
        let select_img = find_button_image(bar.upcast_ref(), "選択")
            .expect("select button icon");
        assert_arrow(&select_img, "arrow-up-icon", None);
        let pin_img = find_button_image(bar.upcast_ref(), "仮留")
            .expect("pin button icon");
        assert_arrow(&pin_img, "arrow-down-icon", Some("icon-rotate-down"));

        let narrow = focus.build_actions_row(
            std::slice::from_ref(&tag_item),
            Some(false),
            false,
            false,
            &Editability::NotApplicable,
            1,
        );
        let more_btn = crate::widget_descendants(narrow.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-more-actions-btn")
            .and_downcast::<gtk::Button>()
            .expect("more button");
        more_btn.emit_clicked();
        let menu = crate::widget_descendants(overlay.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-more-actions-menu")
            .expect("overflow menu");
        let ov_select =
            find_button_image(&menu, "選択").expect("overflow select icon");
        assert_arrow(&ov_select, "arrow-up-icon", None);
        let ov_pin =
            find_button_image(&menu, "仮留").expect("overflow pin icon");
        assert_arrow(&ov_pin, "arrow-down-icon", Some("icon-rotate-down"));
    });
}

#[test]
fn actions_bar_reflow_folds_and_restores_buttons_dynamically() {
    crate::on_gtk_thread(|| {
        use relm4::gtk::{self, prelude::*};
        use ttfm::types::ItemId;

        use crate::app::Msg;
        use crate::domain::tags::parse_tag;
        use crate::focus::model::virtual_tag_item;
        use crate::focus::preview::Editability;
        use crate::focus::FocusOverlay;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let shell = UiShell {
            tx,
            panel: panel.clone(),
        };
        let focus = FocusOverlay::new(
            &overlay,
            &shell,
            crate::domain::db::Db::shared_samples(),
        );
        let mut tag_item =
            virtual_tag_item(&parse_tag("project:selector").unwrap());
        tag_item.id = ItemId::Stored(102);

        let bar = focus.build_dynamic_actions_row(
            std::slice::from_ref(&tag_item),
            Some(false),
            false,
            false,
            &Editability::NotApplicable,
            800,
        );
        let inline_labels = |root: &gtk::Widget| -> Vec<String> {
            crate::widget_descendants(root)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Button>().ok())
                .filter_map(|btn| {
                    if btn.widget_name() == "focus-more-actions-btn" {
                        return Some("▾".to_string());
                    }
                    crate::widget_descendants(btn.upcast_ref())
                        .into_iter()
                        .find_map(|w| {
                            w.downcast::<gtk::Label>()
                                .ok()
                                .map(|l| l.text().to_string())
                        })
                })
                .collect()
        };

        let wide = inline_labels(bar.root.upcast_ref());
        assert!(wide.iter().any(|l| l == "仮留"), "{wide:?}");
        assert!(wide.iter().any(|l| l == "選択"), "{wide:?}");

        assert!(bar.reflow(120));
        assert!(!bar.reflow(120));
        let narrow = inline_labels(bar.root.upcast_ref());
        assert!(!narrow.iter().any(|l| l == "仮留"), "{narrow:?}");
        assert!(narrow.iter().any(|l| l == "▾"), "{narrow:?}");

        let more_btn = crate::widget_descendants(bar.root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-more-actions-btn")
            .and_downcast::<gtk::Button>()
            .expect("more button");
        more_btn.emit_clicked();
        let menu = crate::widget_descendants(overlay.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-more-actions-menu")
            .expect("overflow menu");
        assert!(
            inline_labels(&menu).iter().any(|l| l == "仮留"),
            "{:?}",
            inline_labels(&menu)
        );
        panel.close();

        assert!(bar.reflow(800));
        let restored = inline_labels(bar.root.upcast_ref());
        assert!(restored.iter().any(|l| l == "仮留"), "{restored:?}");
        assert!(restored.iter().any(|l| l == "選択"), "{restored:?}");
    });
}

#[test]
fn volatile_def_items_report_kind_actions_and_register_target() {
    use super::model::{focus_actions_for, FocusAction};
    use crate::domain::tags::{
        effective_def_kind, parse_tag, registerable_volatile_def, DefItemKind,
        VolatileDefTarget,
    };
    use ttfm::types::{ItemId, Origin, SType};
    use ttfm::{Item, ItemKind, TagType, TypedTag};

    let mut vol_tag = Item::new_empty(ItemId::Volatile(1), ItemKind::Volatile);
    vol_tag
        .tags
        .push(TypedTag::new("type", "tag"), Origin::Builtin);
    vol_tag.tags.push(
        TypedTag::new(SType::Name, "project:volatile_demo"),
        Origin::Builtin,
    );
    assert_eq!(effective_def_kind(&vol_tag), Some(DefItemKind::Tag));
    let expected_tag = parse_tag("project:volatile_demo").unwrap();
    assert_eq!(
        registerable_volatile_def(&vol_tag),
        Some(VolatileDefTarget::Tag(expected_tag.clone()))
    );
    assert_eq!(
        focus_actions_for(&[vol_tag]),
        vec![
            FocusAction::RegisterDef(VolatileDefTarget::Tag(expected_tag)),
            FocusAction::QueryReplace("project:volatile_demo".into()),
            FocusAction::QueryAppend("project:volatile_demo".into()),
            FocusAction::ShowAsItem("tag:\"project:volatile_demo\"".into()),
        ]
    );

    let mut vol_type = Item::new_empty(ItemId::Volatile(2), ItemKind::Volatile);
    vol_type
        .tags
        .push(TypedTag::new("type", "type"), Origin::Builtin);
    vol_type
        .tags
        .push(TypedTag::new(SType::Name, "mood"), Origin::Builtin);
    assert_eq!(effective_def_kind(&vol_type), Some(DefItemKind::Type));
    assert_eq!(
        registerable_volatile_def(&vol_type),
        Some(VolatileDefTarget::Type(TagType::from("mood")))
    );

    let mut vol_builtin =
        Item::new_empty(ItemId::Volatile(3), ItemKind::Volatile);
    vol_builtin
        .tags
        .push(TypedTag::new("type", "type"), Origin::Builtin);
    vol_builtin
        .tags
        .push(TypedTag::new(SType::Name, "size"), Origin::Builtin);
    assert_eq!(effective_def_kind(&vol_builtin), Some(DefItemKind::Type));
    assert_eq!(registerable_volatile_def(&vol_builtin), None);

    let plain_vol = Item::new_empty(ItemId::Volatile(4), ItemKind::Volatile);
    assert_eq!(effective_def_kind(&plain_vol), None);
    assert_eq!(registerable_volatile_def(&plain_vol), None);
}

#[test]
fn focus_tag_area_handle_hover_links_strip_chevron_and_clears_on_resize() {
    crate::on_gtk_thread(|| {
        use relm4::gtk::{self, prelude::*};

        use crate::app::Msg;
        use crate::focus::tag_area::FocusTagArea;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let area =
            FocusTagArea::new(&shell, crate::domain::db::Db::shared_samples());
        area.set_panel_geometry(false, 260, 440);
        area.rebuild();
        overlay.set_child(Some(&area.root));
        let _win = crate::test_window(420, 480, &overlay);
        let main = gtk::glib::MainContext::default();
        while main.iteration(false) {}

        let find = |name: &str| {
            crate::widget_descendants(area.root.upcast_ref())
                .into_iter()
                .find(|w| w.widget_name() == name)
                .unwrap_or_else(|| panic!("missing widget {name}"))
        };
        let motion_of = |w: &gtk::Widget| {
            let ctrls = w.observe_controllers();
            (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|c| c.downcast::<gtk::EventControllerMotion>().ok())
                .expect("EventControllerMotion must exist")
        };

        let strip = find("fc-collapse-btn");
        let handle = find("fc-resize-handle");
        let chevron = find("fc-strip-chevron");
        assert!(chevron.width() > 0 && chevron.height() > 0);

        let handle_motion = motion_of(&handle);
        assert!(!strip.has_css_class("fc-strip-linked-hover"));
        handle_motion.emit_by_name::<()>("enter", &[&4.0_f64, &4.0_f64]);
        assert!(strip.has_css_class("fc-strip-linked-hover"));
        handle_motion.emit_by_name::<()>("leave", &[]);
        assert!(!strip.has_css_class("fc-strip-linked-hover"));

        handle.add_css_class("fc-resizing");
        handle_motion.emit_by_name::<()>("enter", &[&4.0_f64, &4.0_f64]);
        assert!(!strip.has_css_class("fc-strip-linked-hover"));
        handle.remove_css_class("fc-resizing");

        let ctrls = handle.observe_controllers();
        let drag = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|c| c.downcast::<gtk::GestureDrag>().ok())
            .expect("GestureDrag must exist");
        handle_motion.emit_by_name::<()>("enter", &[&4.0_f64, &4.0_f64]);
        assert!(strip.has_css_class("fc-strip-linked-hover"));
        drag.emit_by_name::<()>("drag-begin", &[&4.0_f64, &4.0_f64]);
        drag.emit_by_name::<()>("drag-update", &[&12.0_f64, &0.0_f64]);
        assert!(!strip.has_css_class("fc-strip-linked-hover"));
        drag.emit_by_name::<()>("drag-end", &[&12.0_f64, &0.0_f64]);
    });
}
