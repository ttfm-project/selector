use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::edit::confirm::TargetConflict;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};

use super::env::{parse_linux_mountinfo, MockPathEnv, RealPathEnv};
use super::exec::execute_path_card_plan;
use super::path_parts::{
    filter_dir_candidates, format_dir_on_commit, format_drv_on_commit,
    format_ext_on_commit, format_multi_serial_stem, format_part_placeholder,
    highlight_dir_markup, join_path, relative_dirs_for_drv,
    split_path_with_mounts, strip_line_breaks,
};
use super::preflight::{
    build_path_card_plan, checklist_row_order, compute_auto_card_width,
    compute_resized_card_width, evaluate_preflight, jump_target_source_indices,
    next_conflict_rename_path, next_jump_index, next_serial_path_fast,
    plan_multi_display_rows, ChecklistRowKind, ConsentState, EditSide,
    JumpCategory, MultiDisplayEntry, MultiPreviewRow, PreflightInput,
    PreflightState,
};
use super::{
    build_path_card_form, is_relocate_tag, relocate_initial_focus,
    source_items_from_items, InitialFocus, OpKind, PathCardPlan,
    PathCardRequest, PathConflictChoice, PathSourceItem, PlannedPathOp,
    SerialSep,
};
use crate::domain::db::Db;
use crate::kit::overlay::Modal;
use crate::test_support::TempHome;

fn linux_mounts() -> Vec<String> {
    vec![
        "/".into(),
        "/home/".into(),
        "/mnt/c/".into(),
        "/mnt/d/".into(),
        "/tmp/".into(),
    ]
}

fn mock_linux_env() -> Rc<MockPathEnv> {
    MockPathEnv::new(
        &[
            "/home/sen/docs/cat.png",
            "/home/sen/docs/note.md",
            "/home/sen/docs/linked.png",
            "/home/sen/backup/linked.png",
            "/home/sen/archive/note.md",
            "/home/sen/archive/existing.png",
        ],
        &[
            "/",
            "/home",
            "/home/sen",
            "/home/sen/docs",
            "/home/sen/backup",
            "/home/sen/archive",
            "/home/sen/archive/sub",
            "/home/sen/projects",
            "/home/sen/projects/2026",
            "/home/sen/projects/2026/design_review",
            "/mnt/c",
            "/mnt/c/Users",
            "/mnt/c/Users/sen",
            "/mnt/c/Users/sen/Documents",
            "/mnt/d",
            "/tmp",
            "/tmp/scratch",
        ],
        &["/tmp/scratch"],
        &["/home/sen/docs/linked.png"],
        &["/", "/home/", "/mnt/c/", "/mnt/d/", "/tmp/"],
    )
}

#[test]
fn relocate_tag_classification_and_initial_focus() {
    assert!(is_relocate_tag(&TagType::Base(SType::Path)));
    assert!(is_relocate_tag(&TagType::Base(SType::Parentdir)));
    assert!(is_relocate_tag(&TagType::Base(SType::Filename)));
    assert!(is_relocate_tag(&TagType::Base(SType::Stem)));
    assert!(is_relocate_tag(&TagType::Base(SType::Extension)));
    assert!(!is_relocate_tag(&TagType::from("project")));
    assert!(!is_relocate_tag(&TagType::Base(SType::Name)));

    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Path)),
        InitialFocus::FullPath
    );
    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Parentdir)),
        InitialFocus::Dir
    );
    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Filename)),
        InitialFocus::Stem
    );
    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Stem)),
        InitialFocus::Stem
    );
    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Extension)),
        InitialFocus::Ext
    );
}

#[test]
fn parse_linux_mountinfo_filters_pseudo_and_unescapes_paths() {
    let sample = "\
1 0 0:1 / / rw,relatime - ext4 /dev/sda1 rw
2 1 0:2 / /proc rw - proc proc rw
3 1 0:3 / /sys rw - sysfs sysfs rw
4 1 0:4 / /run/user/1000 rw - tmpfs tmpfs rw
5 1 0:5 / /tmp rw - tmpfs tmpfs rw
6 1 0:6 / /mnt/wslg rw - tmpfs none rw
7 1 0:7 / /mnt/c rw - 9p drvfs rw
8 1 0:8 / /media/sen/My\\040Disk rw - exfat /dev/sdb1 rw
9 1 0:9 / /home rw - btrfs /dev/sda2 rw
10 1 8:48 /wslAbc /wslAbc ro - ext4 /dev/sdd rw
";
    let mounts = parse_linux_mountinfo(sample);
    assert_eq!(
        mounts,
        vec!["/", "/home/", "/media/sen/My Disk/", "/mnt/c/", "/tmp/",]
    );
}

#[test]
fn split_path_with_mounts_uses_longest_prefix_and_windows_drives() {
    let mounts = vec!["/".into(), "/mnt/c/".into(), "/media/sen/USB/".into()];
    let p1 = split_path_with_mounts("/home/sen/docs/a.png", false, &mounts);
    assert_eq!(p1.drv, "/");
    assert_eq!(p1.dir, "home/sen/docs/");
    assert_eq!(p1.stem, "a");
    assert_eq!(p1.ext, ".png");

    let p2 = split_path_with_mounts(
        "/media/sen/USB/photos/b.tar.gz",
        false,
        &mounts,
    );
    assert_eq!(p2.drv, "/media/sen/USB/");
    assert_eq!(p2.dir, "photos/");
    assert_eq!(p2.stem, "b");
    assert_eq!(p2.ext, ".tar.gz");
    assert_eq!(join_path(&p2, false), "/media/sen/USB/photos/b.tar.gz");

    let p3 = split_path_with_mounts(r"C:\Users\sen\report.md", false, &mounts);
    assert_eq!(p3.drv, r"C:\");
    assert_eq!(p3.dir, r"Users\sen\");
    assert!(p3.windows_sep);
    assert_eq!(format_drv_on_commit("c:", true), r"c:\");
    assert_eq!(format_dir_on_commit("a/b", false), "a/b/");
    assert_eq!(format_ext_on_commit("png"), ".png");
}

#[test]
fn source_items_from_items_expands_hardlinks_and_itemfile() {
    let mut hl = Item::new_empty(ItemId::Stored(1), ItemKind::File);
    hl.tags.push(
        TypedTag::new(SType::Path, "/home/sen/a/shared.png"),
        Origin::File,
    );
    hl.tags.push(
        TypedTag::new(SType::Path, "/home/sen/b/shared.png"),
        Origin::File,
    );

    let mut housed = Item::new_empty(ItemId::Stored(2), ItemKind::File);
    housed.tags.push(
        TypedTag::new(SType::Itemfile, "/villa/2/memo.md"),
        Origin::Builtin,
    );
    housed
        .tags
        .push(TypedTag::new(SType::Filename, "memo.md"), Origin::File);

    let expanded = source_items_from_items(
        &[hl, housed],
        Some(std::path::Path::new("/dest")),
    );
    assert_eq!(expanded.len(), 3);
    assert!(expanded[0].is_hardlink_entry);
    assert!(expanded[1].is_hardlink_entry);
    assert_eq!(
        expanded[0].default_to_path.as_deref(),
        Some("/dest/shared.png")
    );
    assert!(expanded[2].is_itemfile);
    assert!(!expanded[2].is_hardlink_entry);
    assert_eq!(
        expanded[2].default_to_path.as_deref(),
        Some("/dest/memo.md")
    );
}

#[test]
fn path_part_completion_and_serial_helpers_work() {
    let env = mock_linux_env();
    let dirs = relative_dirs_for_drv(env.as_ref(), "/home/");
    assert!(dirs.contains(&"sen/projects/2026/design_review/".to_string()));
    let filtered = filter_dir_candidates(&dirs, "2026 review");
    assert_eq!(filtered, vec!["sen/projects/2026/design_review/"]);
    let markup =
        highlight_dir_markup("sen/projects/2026/design_review/", "2026 review");
    assert!(markup.contains("<b><span foreground=\"#99c1f1\">2026</span></b>"));
    assert!(
        markup.contains("<b><span foreground=\"#99c1f1\">review</span></b>")
    );

    assert_eq!(strip_line_breaks("/a\r\nb\nc"), "/abc");
    assert_eq!(
        format_multi_serial_stem("trip_{2}", 5, SerialSep::Underscore),
        "trip_{2}_01"
    );
    assert_eq!(
        format_multi_serial_stem("photo", 500, SerialSep::Underscore),
        "photo_001"
    );
    let stems: Vec<String> = ["cat01", "note01", "dog01", "README01", "memo01"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert_eq!(
        format_part_placeholder(&stems).as_deref(),
        Some("cat01, note01, ..., memo01")
    );
}

#[test]
fn preflight_checklist_order_rename_serial_jump_and_width() {
    let base = PreflightState {
        hard_error: None,
        no_change: false,
        show_dir_row: true,
        from_ok: true,
        from_label: "From があります".into(),
        extra_error_message: None,
        conflict_kind: Some(TargetConflict::Exists),
        conflict_count: 1,
        conflict_key: Some("exists:/a".into()),
        conflict_prefix: "既存ファイルがあるため".into(),
        conflict_label: String::new(),
        missing_dir_key: None,
        dir_label: "dir があります".into(),
        outside_index_key: Some("/tmp/scratch".into()),
        replaced_key: None,
        is_multi: true,
        multi_items: vec![],
    };
    assert_eq!(
        checklist_row_order(&base),
        [
            ChecklistRowKind::ExtraErr,
            ChecklistRowKind::From,
            ChecklistRowKind::Conflict,
            ChecklistRowKind::Dir,
            ChecklistRowKind::OutsideIndex,
            ChecklistRowKind::Replaced,
            ChecklistRowKind::Inherit,
        ]
    );
    let mut err_from = base.clone();
    err_from.from_ok = false;
    assert_eq!(checklist_row_order(&err_from)[0], ChecklistRowKind::From);

    let mut taken = HashSet::new();
    assert_eq!(
        next_conflict_rename_path("/home/sen/archive/aaa.txt", &taken),
        "/home/sen/archive/aaa_1.txt"
    );
    taken.insert("/home/sen/archive/aaa_1.txt".into());
    assert_eq!(
        next_conflict_rename_path("/home/sen/archive/aaa.txt", &taken),
        "/home/sen/archive/aaa_2.txt"
    );

    let mut serial_taken = HashSet::new();
    let mut counters = HashMap::new();
    let mut seen = HashSet::new();
    for _ in 0..500 {
        let p = next_serial_path_fast(
            "/home/sen/archive/photo.png",
            &mut serial_taken,
            &mut counters,
            3,
            SerialSep::Underscore,
            &|_| false,
        );
        assert!(seen.insert(p));
    }
    assert_eq!(seen.len(), 500);

    let rows: Vec<MultiPreviewRow> = (0..305)
        .map(|i| MultiPreviewRow {
            source_idx: i,
            from: format!("f{i}.png"),
            to: format!("t{i}.png"),
            warn: i >= 300,
            err: false,
            dim: false,
            same_path: false,
            missing_from: false,
            from_readonly: false,
            matched: true,
            included: true,
            has_conflict: i >= 300,
        })
        .collect();
    let entries = plan_multi_display_rows(&rows, 0);
    assert!(matches!(
        entries.last(),
        Some(MultiDisplayEntry::Ellipsis(_))
    ));

    assert_eq!(next_jump_index(None, JumpCategory::Conflict, 3), Some(0));
    assert_eq!(
        next_jump_index(
            Some((JumpCategory::Conflict, 0)),
            JumpCategory::Conflict,
            3
        ),
        Some(1)
    );
    assert_eq!(compute_auto_card_width(40), 560);
    assert_eq!(compute_auto_card_width(120), 720);
    assert_eq!(compute_resized_card_width(560, 50.0, true, 900), 660);

    let env = mock_linux_env();
    let mounts = linux_mounts();
    let sources = vec![
        PathSourceItem {
            item_id: ItemId::Stored(1),
            from_path: "/home/sen/docs/cat.png".into(),
            is_itemfile: false,
            is_hardlink_entry: false,
            is_dir: false,
            is_abstract_item: false,
            display_name: None,
            default_filename: None,
            default_to_path: None,
        },
        PathSourceItem {
            item_id: ItemId::Stored(2),
            from_path: "/home/sen/docs/note.md".into(),
            is_itemfile: false,
            is_hardlink_entry: false,
            is_dir: false,
            is_abstract_item: false,
            display_name: None,
            default_filename: None,
            default_to_path: None,
        },
    ];
    let src_paths = vec![
        "/home/sen/docs/cat.png".to_string(),
        "/home/sen/docs/note.md".to_string(),
    ];
    let from_p = split_path_with_mounts("", true, &mounts);
    let to_p = split_path_with_mounts("/home/sen/archive/", true, &mounts);
    let state = evaluate_preflight(&PreflightInput {
        op: OpKind::Move,
        from_raw: "",
        to_raw: "/home/sen/archive/",
        to_parts: &to_p,
        from_parts: &from_p,
        active_side: EditSide::To,
        dir_only: false,
        source_is_dir: false,
        source_is_itemfile: false,
        source_is_abstract_item: false,
        source_paths: &src_paths,
        source_abstract_flags: &[false, false],
        source_display_names: &[None, None],
        source_default_filenames: &[None, None],
        to_overrides: &[None, None],
        row_included: &[true, true],
        serial_mode: false,
        serial_sep: SerialSep::None,
        env: env.as_ref(),
    });
    assert_eq!(state.from_label, "From があります");
    let targets = jump_target_source_indices(
        JumpCategory::Conflict,
        &state,
        env.as_ref(),
    );
    assert_eq!(targets, vec![1]);
    let mut consent = ConsentState::default();
    consent.sync_with(&state);
    assert_eq!(consent.conflict_choice, Some(PathConflictChoice::Rename));
    let plan = build_path_card_plan(
        OpKind::Move,
        &sources,
        "/home/sen/archive/",
        &state,
        &consent,
        false,
        true,
        vec![],
    )
    .expect("plan should build");
    assert_eq!(
        plan.items[1].to,
        PathBuf::from("/home/sen/archive/note_1.md")
    );
}

#[test]
fn execute_path_card_plan_handles_move_copy_overwrite_skip_mkdir_and_hardlink()
{
    let dir = TempHome::new("path-card-exec-real-db");
    let src_dir = dir.join("src");
    let dst_dir = dir.join("dst");
    let new_dir = dir.join("new_sub");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let f_move = src_dir.join("a.txt");
    let f_copy = src_dir.join("b.txt");
    let f_exist = dst_dir.join("exist.txt");
    let f_over_src = src_dir.join("exist.txt");
    let f_hl_1 = src_dir.join("hl1.txt");
    let f_hl_2 = src_dir.join("hl2.txt");
    fs::write(&f_move, "move-data").unwrap();
    fs::write(&f_copy, "copy-data").unwrap();
    fs::write(&f_exist, "old-data").unwrap();
    fs::write(&f_over_src, "new-data").unwrap();
    fs::write(&f_hl_1, "hl-data").unwrap();
    fs::hard_link(&f_hl_1, &f_hl_2).unwrap();

    let db = Db::with_samples().unwrap();
    db.register(&[
        src_dir.clone(),
        dst_dir.clone(),
        f_move.clone(),
        f_copy.clone(),
        f_exist.clone(),
        f_over_src.clone(),
        f_hl_1.clone(),
        f_hl_2.clone(),
    ])
    .unwrap();

    let item_of = |p: &std::path::Path| {
        db.items(&format!("path:\"{}\"", p.display()))
            .unwrap()
            .pop()
            .unwrap()
    };
    let a = item_of(&f_move);
    let b = item_of(&f_copy);
    let over = item_of(&f_over_src);
    let hl = item_of(&f_hl_1);

    let (plan_mv, plan_cp, plan_ov, plan_hl) = (
        PathCardPlan {
            op: OpKind::Move,
            inherit_tags: true,
            allow_mkdir: true,
            allow_add_index: true,
            refresh_replaced_paths: vec![],
            items: vec![PlannedPathOp {
                item_id: a.id,
                from: f_move.clone(),
                to: new_dir.join("a_moved.txt"),
                is_itemfile: false,
                is_hardlink_entry: false,
                is_abstract_item: false,
                skip: false,
                overwrite: false,
            }],
        },
        PathCardPlan {
            op: OpKind::Copy,
            inherit_tags: false,
            allow_mkdir: false,
            allow_add_index: true,
            refresh_replaced_paths: vec![],
            items: vec![PlannedPathOp {
                item_id: b.id,
                from: f_copy.clone(),
                to: dst_dir.join("b_copy.txt"),
                is_itemfile: false,
                is_hardlink_entry: false,
                is_abstract_item: false,
                skip: false,
                overwrite: false,
            }],
        },
        PathCardPlan {
            op: OpKind::Move,
            inherit_tags: true,
            allow_mkdir: false,
            allow_add_index: true,
            refresh_replaced_paths: vec![],
            items: vec![
                PlannedPathOp {
                    item_id: over.id,
                    from: f_over_src.clone(),
                    to: f_exist.clone(),
                    is_itemfile: false,
                    is_hardlink_entry: false,
                    is_abstract_item: false,
                    skip: false,
                    overwrite: true,
                },
                PlannedPathOp {
                    item_id: b.id,
                    from: f_copy.clone(),
                    to: dst_dir.join("skipped.txt"),
                    is_itemfile: false,
                    is_hardlink_entry: false,
                    is_abstract_item: false,
                    skip: true,
                    overwrite: false,
                },
            ],
        },
        PathCardPlan {
            op: OpKind::Move,
            inherit_tags: true,
            allow_mkdir: false,
            allow_add_index: true,
            refresh_replaced_paths: vec![],
            items: vec![PlannedPathOp {
                item_id: hl.id,
                from: f_hl_1.clone(),
                to: dst_dir.join("hl1_moved.txt"),
                is_itemfile: false,
                is_hardlink_entry: true,
                is_abstract_item: false,
                skip: false,
                overwrite: false,
            }],
        },
    );

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);

        assert!(execute_path_card_plan(&db, &modal, &plan_mv).unwrap() > 0);
        assert!(!f_move.exists());
        assert!(new_dir.join("a_moved.txt").exists());

        assert!(execute_path_card_plan(&db, &modal, &plan_cp).unwrap() > 0);
        assert!(f_copy.exists());
        assert!(dst_dir.join("b_copy.txt").exists());

        assert!(execute_path_card_plan(&db, &modal, &plan_ov).unwrap() > 0);
        assert!(!f_over_src.exists());
        assert_eq!(fs::read_to_string(&f_exist).unwrap(), "new-data");
        assert!(!dst_dir.join("skipped.txt").exists());

        assert!(execute_path_card_plan(&db, &modal, &plan_hl).unwrap() > 0);
        assert!(f_hl_2.exists());
        assert!(dst_dir.join("hl1_moved.txt").exists());
        assert!(!f_hl_1.exists());
    });
}

#[test]
fn path_card_form_has_no_strong_reference_cycle_and_matches_ux_rules() {
    crate::on_gtk_thread(|| {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let env = mock_linux_env();
        let req = PathCardRequest {
            op: OpKind::Move,
            show_back: true,
            initial_focus: InitialFocus::Confirm,
            sources: vec![
                PathSourceItem {
                    item_id: ItemId::Stored(1),
                    from_path: "/home/sen/docs/cat.png".into(),
                    is_itemfile: false,
                    is_hardlink_entry: false,
                    is_dir: false,
                    is_abstract_item: false,
                    display_name: None,
                    default_filename: None,
                    default_to_path: None,
                },
                PathSourceItem {
                    item_id: ItemId::Stored(2),
                    from_path: "/home/sen/docs/note.md".into(),
                    is_itemfile: false,
                    is_hardlink_entry: false,
                    is_dir: false,
                    is_abstract_item: false,
                    display_name: None,
                    default_filename: None,
                    default_to_path: None,
                },
            ],
            dest_dir: Some(PathBuf::from("/home/sen/archive")),
            relocate_tags: Vec::new(),
            skipped_non_file: 1,
            env,
            on_refresh: None,
        };
        let form = build_path_card_form(req, None, None, &modal);
        assert_eq!(form.state_ref().from_row_text(), "From があります");
        assert_eq!(
            form.state_ref().first_conflict_option_label().as_deref(),
            Some("Rename")
        );
        form.state_ref().set_serial_for_test(true);
        assert_eq!(
            form.state_ref().stem_entry_texts(),
            (String::new(), Some("cat01, note01".to_string()))
        );
        form.state_ref().set_serial_for_test(false);
        assert_eq!(
            form.state_ref().stem_entry_texts(),
            (String::new(), Some("cat, note".to_string()))
        );

        let weak_state = form.weak_state();
        let weak_root = form.root.downgrade();
        drop(form);
        drop(modal);
        drop(overlay);
        assert!(
            weak_state.upgrade().is_none(),
            "PathCardForm must not retain strong reference cycles in CardState"
        );
        assert!(
            weak_root.upgrade().is_none(),
            "PathCardForm root widget must not leak"
        );
    });
}

#[test]
fn abstract_item_shows_readonly_parenthesized_from_and_fileizes_on_real_db() {
    let dir = TempHome::new("path-card-abstract-fileize");
    let dst_dir = dir.join("dst");
    fs::create_dir_all(&dst_dir).unwrap();

    let db = Db::with_samples().unwrap();
    db.register(&[dst_dir.clone()]).unwrap();
    let create_res = db
        .edit_noconfirm(
            "new::",
            Some("name:design_memo project:alpha"),
            ttfm::edit::QueryType::Tag,
        )
        .unwrap();
    assert!(create_res.new_items > 0 || create_res.updated > 0);
    let abs_item = db
        .items("name:design_memo")
        .unwrap()
        .into_iter()
        .find(|i| i.item_kind == ItemKind::Item)
        .expect("abstract item should exist");
    let dst_str = dst_dir.to_string_lossy().to_string();

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let db = Rc::new(db);
        let env =
            RealPathEnv::from_db(&db, &[abs_item.clone()], Some(&dst_dir));
        let req = PathCardRequest {
            op: OpKind::Move,
            show_back: false,
            initial_focus: InitialFocus::Confirm,
            sources: source_items_from_items(&[abs_item], None),
            dest_dir: None,
            relocate_tags: vec![TypedTag::new(SType::Parentdir, dst_str)],
            skipped_non_file: 0,
            env,
            on_refresh: None,
        };
        let form = build_path_card_form(req, None, None, &modal);
        assert_eq!(
            form.state_ref().from_card_texts(),
            ("design_memo".to_string(), String::new())
        );
        assert_eq!(form.state_ref().from_preview_text(), "(design_memo)");
        assert_eq!(form.state_ref().confirm_label(), "ファイル化");
        assert_eq!(
            form.state_ref().to_raw_text(),
            dst_dir.join("design_memo").to_string_lossy()
        );
        assert_eq!(
            form.state_ref().from_row_text(),
            "From: 新規ファイル化（実ファイルなし）"
        );
        form.state_ref().switch_side_for_test(EditSide::From);
        assert!(!form.state_ref().from_entries_editable());

        let plan = form.resolve_plan().expect("fileize plan");
        let executed = execute_path_card_plan(&db, &modal, &plan).unwrap();
        assert!(executed > 0);
        let created_path = dst_dir.join("design_memo");
        assert!(created_path.exists());
        let file_items = db
            .items(&format!("path:\"{}\"", created_path.display()))
            .unwrap();
        assert_eq!(file_items.len(), 1);
        assert_eq!(file_items[0].item_kind, ItemKind::File);
        assert!(file_items[0]
            .tags
            .entries
            .iter()
            .any(|e| e.typed_tag == TypedTag::new("project", "alpha")));
    });
}

#[test]
fn itemfile_keeps_itemfile_path_in_from_preview() {
    crate::on_gtk_thread(|| {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let mut housed = Item::new_empty(ItemId::Stored(5), ItemKind::File);
        housed.tags.push(
            TypedTag::new(SType::Itemfile, "/villa/5/memo.md"),
            Origin::Builtin,
        );
        housed
            .tags
            .push(TypedTag::new(SType::Filename, "memo.md"), Origin::File);
        let env = mock_linux_env();
        let req = PathCardRequest {
            op: OpKind::Move,
            show_back: false,
            initial_focus: InitialFocus::Confirm,
            sources: source_items_from_items(&[housed], None),
            dest_dir: None,
            relocate_tags: vec![TypedTag::new(
                SType::Parentdir,
                "/home/sen/archive",
            )],
            skipped_non_file: 0,
            env,
            on_refresh: None,
        };
        let form = build_path_card_form(req, None, None, &modal);
        assert_eq!(form.state_ref().from_preview_text(), "/villa/5/memo.md");
        assert_eq!(form.state_ref().to_raw_text(), "/home/sen/archive/memo.md");
    });
}

#[test]
fn mixed_file_and_abstract_item_handles_move_and_skips_abstract_in_copy() {
    crate::on_gtk_thread(|| {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let mut file_item = Item::new_empty(ItemId::Stored(1), ItemKind::File);
        file_item.tags.push(
            TypedTag::new(SType::Path, "/home/sen/docs/cat.png"),
            Origin::File,
        );
        let mut abs_item = Item::new_empty(ItemId::Stored(2), ItemKind::Item);
        abs_item
            .tags
            .push(TypedTag::new(SType::Name, "myitem1"), Origin::User);
        let sources = source_items_from_items(&[file_item, abs_item], None);
        let env = mock_linux_env();
        let req_mv = PathCardRequest {
            op: OpKind::Move,
            show_back: false,
            initial_focus: InitialFocus::Confirm,
            sources: sources.clone(),
            dest_dir: Some(PathBuf::from("/home/sen/archive")),
            relocate_tags: Vec::new(),
            skipped_non_file: 0,
            env: env.clone(),
            on_refresh: None,
        };
        let form_mv = build_path_card_form(req_mv, None, None, &modal);
        form_mv.state_ref().switch_side_for_test(EditSide::From);
        let rows = form_mv.state_ref().multi_from_entries_state();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].2, "real file From entry should be visible");
        assert_eq!(rows[1].0, "(myitem1)");
        assert!(!rows[1].2, "abstract item From entry must be read-only");
        let plan_mv = form_mv.resolve_plan().expect("move plan");
        assert_eq!(plan_mv.items.len(), 2);

        let req_cp = PathCardRequest {
            op: OpKind::Copy,
            show_back: false,
            initial_focus: InitialFocus::Confirm,
            sources,
            dest_dir: Some(PathBuf::from("/home/sen/archive")),
            relocate_tags: Vec::new(),
            skipped_non_file: 0,
            env,
            on_refresh: None,
        };
        let form_cp = build_path_card_form(req_cp, None, None, &modal);
        let plan_cp = form_cp.resolve_plan().expect("copy plan");
        assert_eq!(plan_cp.items.len(), 1);
        assert_eq!(plan_cp.items[0].item_id, ItemId::Stored(1));
    });
}

#[test]
fn relocate_tags_initialize_to_parts_for_single_and_multi() {
    crate::on_gtk_thread(|| {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let mut f1 = Item::new_empty(ItemId::Stored(1), ItemKind::File);
        f1.tags.push(
            TypedTag::new(SType::Path, "/home/sen/docs/cat.png"),
            Origin::File,
        );
        let mut f2 = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        f2.tags.push(
            TypedTag::new(SType::Path, "/home/sen/docs/note.md"),
            Origin::File,
        );
        let env = mock_linux_env();
        let cases = vec![
            (
                vec![TypedTag::new(SType::Parentdir, "/home/sen/archive")],
                "/home/sen/archive/cat.png",
            ),
            (
                vec![TypedTag::new(SType::Filename, "renamed.jpg")],
                "/home/sen/docs/renamed.jpg",
            ),
            (
                vec![TypedTag::new(SType::Stem, "kitty")],
                "/home/sen/docs/kitty.png",
            ),
            (
                vec![TypedTag::new(SType::Extension, "webp")],
                "/home/sen/docs/cat.webp",
            ),
            (
                vec![TypedTag::new(SType::Path, "/home/sen/pics/hero.jpg")],
                "/home/sen/pics/hero.jpg",
            ),
            (
                vec![
                    TypedTag::new(SType::Parentdir, "/home/sen/archive"),
                    TypedTag::new(SType::Extension, "webp"),
                ],
                "/home/sen/archive/cat.webp",
            ),
        ];
        for (tags, expected) in cases {
            let req = PathCardRequest {
                op: OpKind::Move,
                show_back: false,
                initial_focus: InitialFocus::Confirm,
                sources: source_items_from_items(&[f1.clone()], None),
                dest_dir: None,
                relocate_tags: tags,
                skipped_non_file: 0,
                env: env.clone(),
                on_refresh: None,
            };
            let form = build_path_card_form(req, None, None, &modal);
            assert_eq!(form.state_ref().to_raw_text(), expected);
        }

        let multi_req = PathCardRequest {
            op: OpKind::Move,
            show_back: false,
            initial_focus: InitialFocus::Confirm,
            sources: source_items_from_items(&[f1, f2], None),
            dest_dir: None,
            relocate_tags: vec![
                TypedTag::new(SType::Parentdir, "/home/sen/archive"),
                TypedTag::new(SType::Extension, "webp"),
            ],
            skipped_non_file: 0,
            env,
            on_refresh: None,
        };
        let multi_form = build_path_card_form(multi_req, None, None, &modal);
        assert_eq!(
            multi_form.state_ref().to_raw_text(),
            "/home/sen/archive/.webp"
        );
    });
}

#[test]
fn execute_path_card_plan_batches_same_dir_moves_into_single_write() {
    let dir = TempHome::new("path-card-batch");
    let src_dir = dir.join("src");
    let dst_dir = dir.join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();
    let f1 = src_dir.join("one.txt");
    let f2 = src_dir.join("two.txt");
    let f3 = src_dir.join("three.txt");
    fs::write(&f1, "1").unwrap();
    fs::write(&f2, "2").unwrap();
    fs::write(&f3, "3").unwrap();

    let db = Db::with_samples().unwrap();
    let _ = db
        .register(&[
            src_dir.clone(),
            dst_dir.clone(),
            f1.clone(),
            f2.clone(),
            f3.clone(),
        ])
        .unwrap();
    let ids = db.ids_of(&[f1.clone(), f2.clone(), f3.clone()]).unwrap();
    assert_eq!(ids.len(), 3);

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let plan = PathCardPlan {
            op: OpKind::Move,
            inherit_tags: true,
            allow_mkdir: false,
            allow_add_index: true,
            refresh_replaced_paths: Vec::new(),
            items: vec![
                PlannedPathOp {
                    item_id: ids[0],
                    from: f1.clone(),
                    to: dst_dir.join("one.txt"),
                    is_itemfile: false,
                    is_abstract_item: false,
                    is_hardlink_entry: false,
                    overwrite: false,
                    skip: false,
                },
                PlannedPathOp {
                    item_id: ids[1],
                    from: f2.clone(),
                    to: dst_dir.join("two.txt"),
                    is_itemfile: false,
                    is_abstract_item: false,
                    is_hardlink_entry: false,
                    overwrite: false,
                    skip: false,
                },
                PlannedPathOp {
                    item_id: ids[2],
                    from: f3.clone(),
                    to: dst_dir.join("three.txt"),
                    is_itemfile: false,
                    is_abstract_item: false,
                    is_hardlink_entry: false,
                    overwrite: false,
                    skip: false,
                },
            ],
        };
        db.reset_write_query_count();
        let executed = execute_path_card_plan(&db, &modal, &plan).unwrap();
        assert!(executed >= 3);
        assert_eq!(db.write_query_count(), 1);
        assert!(dst_dir.join("one.txt").exists());
        assert!(dst_dir.join("two.txt").exists());
        assert!(dst_dir.join("three.txt").exists());
    });
}

#[test]
fn execute_path_card_plan_batches_interleaved_same_dir_moves() {
    let dir = TempHome::new("path-card-interleaved");
    let src_dir = dir.join("src");
    let dst_a = dir.join("dst_a");
    let dst_b = dir.join("dst_b");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_a).unwrap();
    fs::create_dir_all(&dst_b).unwrap();
    let files = [
        src_dir.join("a1.txt"),
        src_dir.join("b1.txt"),
        src_dir.join("a2.txt"),
        src_dir.join("b2.txt"),
    ];
    for (idx, p) in files.iter().enumerate() {
        fs::write(p, format!("{idx}")).unwrap();
    }

    let db = Db::with_samples().unwrap();
    let _ = db
        .register(&[
            src_dir.clone(),
            dst_a.clone(),
            dst_b.clone(),
            files[0].clone(),
            files[1].clone(),
            files[2].clone(),
            files[3].clone(),
        ])
        .unwrap();
    let ids = db.ids_of(&files).unwrap();
    assert_eq!(ids.len(), 4);

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let op = |item_id, from: &std::path::Path, dst: &std::path::Path| {
            let name = from.file_name().unwrap();
            PlannedPathOp {
                item_id,
                from: from.to_path_buf(),
                to: dst.join(name),
                is_itemfile: false,
                is_abstract_item: false,
                is_hardlink_entry: false,
                overwrite: false,
                skip: false,
            }
        };
        let plan = PathCardPlan {
            op: OpKind::Move,
            inherit_tags: true,
            allow_mkdir: false,
            allow_add_index: true,
            refresh_replaced_paths: Vec::new(),
            items: vec![
                op(ids[0], &files[0], &dst_a),
                op(ids[1], &files[1], &dst_b),
                op(ids[2], &files[2], &dst_a),
                op(ids[3], &files[3], &dst_b),
            ],
        };
        db.reset_write_query_count();
        let executed = execute_path_card_plan(&db, &modal, &plan).unwrap();
        assert!(executed >= 4);
        assert_eq!(db.write_query_count(), 2);
        assert!(dst_a.join("a1.txt").exists());
        assert!(dst_a.join("a2.txt").exists());
        assert!(dst_b.join("b1.txt").exists());
        assert!(dst_b.join("b2.txt").exists());
    });
}
